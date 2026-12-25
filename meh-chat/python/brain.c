/*
 * brain.c - runs a small language model on a really old processor.
 * Made for a Celeron M from 2008: one core, 32 bit, SSE2 and nothing newer.
 *
 *   brain model.meh            talks over stdin/stdout, see "TALKING" at the bottom
 *   brain model.meh --bench    how fast is this pc
 *   brain model.meh --ids "x"  shows how a text is cut into tokens
 *   brain model.meh --logits 1 2 3    prints the scores after these tokens (for tests)
 *
 * The weights are 8 bit numbers in groups of 64 with one scale each. What flows through is
 * 12 bit, so one SSE2 instruction (pmaddwd) does 8 multiplications without losing anything.
 */
#include <emmintrin.h>
#include <fcntl.h>
#include <math.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#define GROUP 64
#define MAX_REPLY 160

typedef struct { int8_t *q; float *s; int rows, cols; } Mat;
typedef struct {
    int dim, hidden, layers, heads, kv, vocab, ctx, merges, im_start, im_end, single_digits;
    float theta, eps;
} Conf;
typedef struct { Mat wq, wk, wv, wo, w1, w2, w3; float *n1, *n2; } Layer;

static Conf C;
static Mat E;                       /* the word table, used for reading and for speaking */
static Layer *L;
static float *last_norm;
static float *K, *V;                /* what it remembers of this conversation */
static float *rope_c, *rope_s;
static float *x, *xb, *q, *hb1, *hb2, *att, *logits;
static int16_t *xi;

static void die(const char *m) { fprintf(stderr, "brain: %s\n", m); exit(1); }
static void *mem(size_t n) {
    void *p = NULL;
    if (posix_memalign(&p, 16, n + 64)) die("not enough memory");
    memset(p, 0, n + 64);
    return p;
}
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }

/* ---------------------------------------------------------------- the math */

static float squeeze(const float *v, int n) {       /* floats -> 12 bit numbers */
    __m128 big = _mm_setzero_ps(), sign = _mm_castsi128_ps(_mm_set1_epi32(0x7fffffff));
    for (int i = 0; i < n; i += 4) big = _mm_max_ps(big, _mm_and_ps(sign, _mm_loadu_ps(v + i)));
    float t[4]; _mm_storeu_ps(t, big);
    float m = t[0]; for (int i = 1; i < 4; i++) if (t[i] > m) m = t[i];
    if (m < 1e-12f) m = 1e-12f;
    __m128 f = _mm_set1_ps(2047.0f / m);
    for (int i = 0; i < n; i += 8)
        _mm_store_si128((__m128i *)(xi + i), _mm_packs_epi32(
            _mm_cvtps_epi32(_mm_mul_ps(f, _mm_loadu_ps(v + i))),
            _mm_cvtps_epi32(_mm_mul_ps(f, _mm_loadu_ps(v + i + 4)))));
    return m / 2047.0f;
}

static void times(float *out, const float *in, const Mat *M) {      /* out = M * in */
    const int n = M->cols, g = n / GROUP;
    const float f = squeeze(in, n);
    for (int r = 0; r < M->rows; r++) {
        const int8_t *w = M->q + (size_t)r * n;
        const float *s = M->s + (size_t)r * g;
        __m128 sum = _mm_setzero_ps();
        const int16_t *a = xi;
        for (int k = 0; k < g; k++) {
            __m128i acc = _mm_setzero_si128();
            for (int i = 0; i < GROUP; i += 16, w += 16, a += 16) {
                __m128i b = _mm_load_si128((const __m128i *)w);
                __m128i lo = _mm_srai_epi16(_mm_unpacklo_epi8(b, b), 8);
                __m128i hi = _mm_srai_epi16(_mm_unpackhi_epi8(b, b), 8);
                acc = _mm_add_epi32(acc, _mm_madd_epi16(lo, _mm_load_si128((const __m128i *)a)));
                acc = _mm_add_epi32(acc, _mm_madd_epi16(hi, _mm_load_si128((const __m128i *)(a + 8))));
            }
            _mm_prefetch((const char *)w + 256, _MM_HINT_T0);
            sum = _mm_add_ps(sum, _mm_mul_ps(_mm_cvtepi32_ps(acc), _mm_load1_ps(s + k)));
        }
        float t[4]; _mm_storeu_ps(t, sum);
        out[r] = (t[0] + t[1] + t[2] + t[3]) * f;
    }
}

static float dot(const float *a, const float *b, int n) {
    __m128 s = _mm_setzero_ps();
    for (int i = 0; i < n; i += 4) s = _mm_add_ps(s, _mm_mul_ps(_mm_loadu_ps(a + i), _mm_loadu_ps(b + i)));
    float t[4]; _mm_storeu_ps(t, s);
    return t[0] + t[1] + t[2] + t[3];
}
static void add_scaled(float *a, const float *b, float f, int n) {
    __m128 m = _mm_set1_ps(f);
    for (int i = 0; i < n; i += 4) _mm_storeu_ps(a + i, _mm_add_ps(_mm_loadu_ps(a + i), _mm_mul_ps(m, _mm_loadu_ps(b + i))));
}
static void norm(float *out, const float *in, const float *w) {
    float f = 1.0f / sqrtf(dot(in, in, C.dim) / C.dim + C.eps);
    __m128 m = _mm_set1_ps(f);
    for (int i = 0; i < C.dim; i += 4) _mm_storeu_ps(out + i, _mm_mul_ps(m, _mm_mul_ps(_mm_loadu_ps(in + i), _mm_loadu_ps(w + i))));
}
static void turn(float *v, int pos, int hd) {
    const float *c = rope_c + pos * (hd / 2), *s = rope_s + pos * (hd / 2);
    for (int i = 0; i < hd / 2; i++) {
        float a = v[i], b = v[i + hd / 2];
        v[i] = a * c[i] - b * s[i];
        v[i + hd / 2] = b * c[i] + a * s[i];
    }
}

/* reads one token. speak = 1: also work out what could come next (only needed for the last one) */
static void step(int token, int pos, int speak) {
    const int hd = C.dim / C.heads, kd = hd * C.kv, per = C.heads / C.kv;
    for (int i = 0; i < C.dim; i++)
        x[i] = E.q[(size_t)token * C.dim + i] * E.s[(size_t)token * (C.dim / GROUP) + i / GROUP];
    for (int l = 0; l < C.layers; l++) {
        Layer *a = L + l;
        float *k = K + ((size_t)l * C.ctx + pos) * kd, *v = V + ((size_t)l * C.ctx + pos) * kd;
        norm(xb, x, a->n1);
        times(q, xb, &a->wq); times(k, xb, &a->wk); times(v, xb, &a->wv);
        for (int h = 0; h < C.heads; h++) turn(q + h * hd, pos, hd);
        for (int h = 0; h < C.kv; h++) turn(k + h * hd, pos, hd);
        memset(xb, 0, C.dim * sizeof(float));
        for (int h = 0; h < C.heads; h++) {
            const float *kk = K + (size_t)l * C.ctx * kd + (h / per) * hd, *vv = V + (size_t)l * C.ctx * kd + (h / per) * hd;
            float top = -1e30f, sum = 0, f = 1.0f / sqrtf(hd);
            for (int p = 0; p <= pos; p++) { att[p] = dot(q + h * hd, kk + (size_t)p * kd, hd) * f; if (att[p] > top) top = att[p]; }
            for (int p = 0; p <= pos; p++) { float d = att[p] - top; att[p] = d < -18 ? 0 : expf(d); sum += att[p]; }
            for (int p = 0; p <= pos; p++) if (att[p] > 0) add_scaled(xb + h * hd, vv + (size_t)p * kd, att[p] / sum, hd);
        }
        times(hb1, xb, &a->wo);
        add_scaled(x, hb1, 1, C.dim);
        norm(xb, x, a->n2);
        times(hb1, xb, &a->w1); times(hb2, xb, &a->w3);
        for (int i = 0; i < C.hidden; i++) hb1[i] = hb1[i] / (1.0f + expf(-hb1[i])) * hb2[i];
        times(xb, hb1, &a->w2);
        add_scaled(x, xb, 1, C.dim);
    }
    if (speak) { norm(xb, x, last_norm); times(logits, xb, &E); }
}

/* ---------------------------------------------------------------- words <-> tokens */

static char **word; static int *word_len; static int byte_id[256];
typedef struct { int a, b, to, rank; } Merge;
static Merge *table; static unsigned table_size;

static unsigned spot(int a, int b) { return ((unsigned)a * 2654435761u ^ (unsigned)b * 40503u * 65537u) & (table_size - 1); }
static Merge *find(int a, int b) {
    for (unsigned i = spot(a, b);; i = (i + 1) & (table_size - 1)) {
        if (table[i].to < 0) return NULL;
        if (table[i].a == a && table[i].b == b) return table + i;
    }
}
static int piece(const unsigned char *s, int n, int *out) {
    static int t[4096]; int c = 0;
    if (n > 4096) n = 4096;
    for (int i = 0; i < n; i++) t[c++] = byte_id[s[i]];
    for (;;) {
        Merge *best = NULL; int at = 0;
        for (int i = 0; i + 1 < c; i++) { Merge *m = find(t[i], t[i + 1]); if (m && (!best || m->rank < best->rank)) { best = m; at = i; } }
        if (!best) break;
        t[at] = best->to; memmove(t + at + 1, t + at + 2, (c - at - 2) * sizeof(int)); c--;
    }
    memcpy(out, t, c * sizeof(int));
    return c;
}
static int kind(const unsigned char *s, int *len) {     /* 1 letter, 2 digit, 3 space, 4 anything else */
    unsigned c = s[0]; *len = 1;
    if (c < 128) return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ? 1 : c >= '0' && c <= '9' ? 2 : c == ' ' || (c >= 9 && c <= 13) ? 3 : 4;
    int n = c >= 0xF0 ? 4 : c >= 0xE0 ? 3 : 2; unsigned u = c & (0x7F >> n);
    for (int i = 1; i < n; i++) { if ((s[i] & 0xC0) != 0x80) { n = i; break; } u = u << 6 | (s[i] & 63); }
    *len = n;
    if (u == 0xA0) return 3;
    if (u < 0xC0) return u == 0xAA || u == 0xB5 || u == 0xBA ? 1 : 4;
    return u == 0xD7 || u == 0xF7 || (u >= 0x2000 && u < 0x2C00) || (u >= 0x3000 && u < 0x3040) || u >= 0xE000 ? 4 : 1;
}
static int encode_part(const unsigned char *s, int n, int *out) {   /* the same cuts GPT-2 makes */
    int c = 0, i = 0;
    while (i < n) {
        int from = i, len, k;
        if (s[i] == '\'' && i + 1 < n) {
            int m = strchr("stmd", s[i + 1]) && s[i + 1] ? 2 : 0;
            if (i + 2 < n && ((s[i + 1] == 'r' && s[i + 2] == 'e') || (s[i + 1] == 'v' && s[i + 2] == 'e') || (s[i + 1] == 'l' && s[i + 2] == 'l'))) m = 3;
            if (m) { c += piece(s + i, m, out + c); i += m; continue; }
        }
        k = kind(s + i, &len);
        if (k == 3) {
            int e = i, l2, prev = i;
            while (e < n && kind(s + e, &l2) == 3) { prev = e; e += l2; }
            if (e < n && s[prev] == ' ') {          /* the last blank belongs to the next word */
                if (prev > i) { c += piece(s + i, prev - i, out + c); i = prev; continue; }
                i = e; k = kind(s + i, &len);
            } else if (e < n) {
                if (prev > i) { c += piece(s + i, prev - i, out + c); i = prev; continue; }
                c += piece(s + i, e - i, out + c); i = e; continue;
            } else { c += piece(s + i, e - i, out + c); i = e; continue; }
        }
        while (i < n && kind(s + i, &len) == k) { i += len; if (i < n && k == 4 && s[i] == '\'' && 0) break; }
        c += piece(s + from, i - from, out + c);
    }
    return c;
}
static int encode(const char *text, int *out) {
    const unsigned char *s = (const unsigned char *)text; int n = strlen(text), c = 0, i = 0;
    if (!C.single_digits) return encode_part(s, n, out);
    while (i < n) {
        int j = i;
        if (s[i] >= '0' && s[i] <= '9') { c += piece(s + i, 1, out + c); i++; continue; }
        while (j < n && !(s[j] >= '0' && s[j] <= '9')) j++;
        c += encode_part(s + i, j - i, out + c); i = j;
    }
    return c;
}

/* ---------------------------------------------------------------- opening the model */

static unsigned char *file; static size_t file_at, file_size;
static void *take(size_t n) {
    void *p = file + file_at;
    if (file_at + n > file_size) die("the model file is not complete, download it again");
    file_at += n; return p;
}
static void align(void) { file_at = (file_at + 63) & ~(size_t)63; }
static Mat mat(int rows, int cols) {
    Mat m = { NULL, NULL, rows, cols };
    align(); m.q = take((size_t)rows * cols);
    align(); m.s = take((size_t)rows * (cols / GROUP) * sizeof(float));
    return m;
}
static float *vec(int n) { align(); return take(n * sizeof(float)); }

static void open_model(const char *path) {
    int fd = open(path, O_RDONLY); struct stat st;
    if (fd < 0 || fstat(fd, &st)) die("cannot open the model file");
    file_size = st.st_size;
    file = mmap(NULL, file_size, PROT_READ, MAP_PRIVATE, fd, 0);
    if (file == MAP_FAILED) die("cannot read the model file");
    if (memcmp(take(8), "MEHBRN1", 8)) die("this is not a .meh model");
    C = *(Conf *)take(sizeof(Conf));
    word = mem(C.vocab * sizeof(char *)); word_len = mem(C.vocab * sizeof(int));
    for (int i = 0; i < C.vocab; i++) { uint16_t n; memcpy(&n, take(2), 2); word_len[i] = n; word[i] = take(n); }
    file_at = (file_at + 3) & ~(size_t)3;
    memcpy(byte_id, take(256 * 4), 256 * 4);
    table_size = 1; while (table_size < (unsigned)C.merges * 2) table_size <<= 1;
    table = mem(table_size * sizeof(Merge));
    for (unsigned i = 0; i < table_size; i++) table[i].to = -1;
    int *m = take((size_t)C.merges * 12);
    for (int i = 0; i < C.merges; i++, m += 3) {
        unsigned h = spot(m[0], m[1]);
        while (table[h].to >= 0) h = (h + 1) & (table_size - 1);
        table[h] = (Merge){ m[0], m[1], m[2], i };
    }
    const int hd = C.dim / C.heads, kd = hd * C.kv;
    E = mat(C.vocab, C.dim);
    L = mem(C.layers * sizeof(Layer));
    for (int l = 0; l < C.layers; l++) {
        Layer *a = L + l;
        a->n1 = vec(C.dim); a->wq = mat(C.dim, C.dim); a->wk = mat(kd, C.dim); a->wv = mat(kd, C.dim); a->wo = mat(C.dim, C.dim);
        a->n2 = vec(C.dim); a->w1 = mat(C.hidden, C.dim); a->w3 = mat(C.hidden, C.dim); a->w2 = mat(C.dim, C.hidden);
    }
    last_norm = vec(C.dim);
    volatile int wake = 0;                  /* read it all once now, so the first answer isn't slow */
    for (size_t i = 0; i < file_size; i += 4096) wake += file[i];
    (void)wake;
    K = mem((size_t)C.layers * C.ctx * kd * 4); V = mem((size_t)C.layers * C.ctx * kd * 4);
    int big = C.hidden > C.dim ? C.hidden : C.dim;
    x = mem(big * 4); xb = mem(big * 4); q = mem(big * 4); hb1 = mem(big * 4); hb2 = mem(big * 4);
    att = mem(C.ctx * 4); logits = mem(C.vocab * 4); xi = mem(big * 2);
    rope_c = mem(C.ctx * hd * 2); rope_s = mem(C.ctx * hd * 2);
    for (int p = 0; p < C.ctx; p++) for (int i = 0; i < hd / 2; i++) {
        double f = p / pow(C.theta, 2.0 * i / hd);
        rope_c[p * (hd / 2) + i] = cos(f); rope_s[p * (hd / 2) + i] = sin(f);
    }
}

/* ---------------------------------------------------------------- picking the next word */

static float heat = 0.7f, top_p = 0.9f, again = 1.15f;
typedef struct { float p; int id; } Pick;
static int by_p(const void *a, const void *b) { float d = ((Pick *)b)->p - ((Pick *)a)->p; return d > 0 ? 1 : d < 0 ? -1 : 0; }

static int choose(const int *said, int n) {
    for (int i = n > 64 ? n - 64 : 0; i < n; i++) {         /* don't repeat yourself */
        int seen = 0; for (int j = i + 1; j < n; j++) if (said[j] == said[i]) { seen = 1; break; }
        if (!seen) logits[said[i]] = logits[said[i]] > 0 ? logits[said[i]] / again : logits[said[i]] * again;
    }
    enum { TOP = 40 }; Pick best[TOP]; int c = 0;
    for (int i = 0; i < C.vocab; i++) {
        if (c == TOP && logits[i] <= best[TOP - 1].p) continue;
        int j = c < TOP ? c++ : TOP - 1;
        while (j > 0 && best[j - 1].p < logits[i]) { best[j] = best[j - 1]; j--; }
        best[j] = (Pick){ logits[i], i };
    }
    if (heat < 0.01f) return best[0].id;
    float sum = 0, first = best[0].p;
    for (int i = 0; i < c; i++) sum += best[i].p = expf((best[i].p - first) / heat);
    qsort(best, c, sizeof(Pick), by_p);
    float run = 0; int keep = 0;
    while (keep < c) { run += best[keep++].p; if (run >= top_p * sum) break; }
    float r = run * (rand() / (RAND_MAX + 1.0f));
    for (int i = 0; i < keep; i++) if ((r -= best[i].p) <= 0) return best[i].id;
    return best[0].id;
}

/* ---------------------------------------------------------------- TALKING
 * One line in, lines out. A new line inside a text is written as \n, a backslash as \\.
 *   say TEXT      -> think N        (it reads, N tokens)
 *                    w PIECE        (one piece of a word, again and again)
 *                    end WORDS SECONDS_READING SECONDS_TALKING
 *   stop          while it talks: be quiet
 *   new           forget this conversation
 *   past TEXT\tTEXT   what you said and what he said before, he reads it and says nothing
 *   heat 0.7      0 = always the same answer, 1.2 = drunk
 *   bye           leave
 */
static void unescape(char *s) {
    char *o = s;
    for (; *s; s++) if (*s == '\\' && s[1]) { s++; *o++ = *s == 'n' ? '\n' : *s; } else *o++ = *s;
    *o = 0;
}
static void put(const char *s, int n) {
    fputs("w ", stdout);
    for (int i = 0; i < n; i++) if (s[i] == '\n') fputs("\\n", stdout); else if (s[i] == '\\') fputs("\\\\", stdout); else fputc(s[i], stdout);
    fputc('\n', stdout); fflush(stdout);
}
static char in_buf[70000]; static int in_n;
static int line_in(char *out, int wait) {       /* 1 = got a line, 0 = nothing there yet, -1 = the other side is gone */
    for (;;) {
        char *nl = memchr(in_buf, '\n', in_n);
        if (nl) {
            int n = nl - in_buf; memcpy(out, in_buf, n); out[n] = 0;
            memmove(in_buf, nl + 1, in_n - n - 1); in_n -= n + 1; return 1;
        }
        struct pollfd p = { 0, POLLIN, 0 };
        if (!wait && poll(&p, 1, 0) <= 0) return 0;
        if (in_n >= (int)sizeof in_buf - 1) in_n = 0;
        int r = read(0, in_buf + in_n, sizeof in_buf - 1 - in_n);
        if (r <= 0) return -1;
        in_n += r;
    }
}

int main(int argc, char **argv) {
    if (argc < 2) die("which model?  brain model.meh");
    open_model(argv[1]);
    static int t[70000]; static char line[70000];
    if (argc > 3 && !strcmp(argv[2], "--ids")) {
        int n = encode(argv[3], t); for (int i = 0; i < n; i++) printf("%d%c", t[i], i + 1 < n ? ' ' : '\n');
        return 0;
    }
    if (argc > 3 && !strcmp(argv[2], "--logits")) {
        for (int i = 3; i < argc; i++) step(atoi(argv[i]), i - 3, i == argc - 1);
        fwrite(logits, 4, C.vocab, stdout); return 0;
    }
    if (argc > 2 && !strcmp(argv[2], "--bench")) {
        double a = now(); step(1, 0, 1); double b = now();
        int n = 0; while (now() - b < 8 && n < C.ctx - 1) { n++; step(100 + n, n, 1); }
        double c = now();
        printf("first one %.2f s, then %.2f tokens a second (about %.1f words)\n", b - a, n / (c - b), n / (c - b) * 0.72);
        return 0;
    }
    srand(time(NULL) ^ getpid());
    printf("ready %d\n", C.vocab); fflush(stdout);
    int pos = 0; static int said[MAX_REPLY + 1]; static int seen[4096]; int seen_n = 0;
    while (line_in(line, 1) == 1) {
        if (!strcmp(line, "bye")) break;
        if (!strcmp(line, "new")) { pos = 0; seen_n = 0; continue; }
        if (!strncmp(line, "heat ", 5)) { heat = atof(line + 5); continue; }
        int past = !strncmp(line, "past ", 5); char *tab = past ? strchr(line, '\t') : NULL;
        if (past && !tab) continue;
        if (!past && strncmp(line, "say ", 4)) continue;
        if (past) { *tab++ = 0; unescape(line + 5); memmove(line + 4, line + 5, strlen(line + 5) + 1); unescape(tab); }
        else unescape(line + 4);
        int n = 0;
        if (pos) { t[n++] = C.im_end; n += encode("\n", t + n); }
        t[n++] = C.im_start; n += encode("user\n", t + n);
        int m = encode(line + 4, t + n); if (m > C.ctx / 2) m = C.ctx / 2; n += m;
        t[n++] = C.im_end; n += encode("\n", t + n);
        t[n++] = C.im_start; n += encode("assistant\n", t + n);
        if (past) {
            n += encode(tab, t + n);
            if (pos + n + MAX_REPLY < C.ctx) for (int i = 0; i < n; i++) step(t[i], pos++, 0);
            continue;
        }
        if (pos + n + MAX_REPLY >= C.ctx) {         /* the head is full: only keep what was just said */
            int cut = pos ? 2 : 0; memmove(t, t + cut, (n - cut) * sizeof(int)); n -= cut; pos = 0; seen_n = 0;
        }
        printf("think %d\n", n); fflush(stdout);
        double a = now(); int quit = 0, talked = 0;
        for (int i = 0; i < n && !quit; i++) {
            step(t[i], pos++, i == n - 1);
            char cmd[70000 / 64]; if (in_n < 1000 && line_in(cmd, 0) == 1 && !strcmp(cmd, "stop")) quit = 1;
        }
        double b = now();
        while (!quit && talked < MAX_REPLY) {
            int from = seen_n > 40 ? seen_n - 40 : 0, sn = 0; static int look[4096];
            for (int i = from; i < seen_n; i++) look[sn++] = seen[i];
            for (int i = 0; i < talked; i++) look[sn++] = said[i];
            int id = choose(look, sn);
            if (id == C.im_end || id == C.im_start || word_len[id] == 0) break;
            said[talked++] = id; put(word[id], word_len[id]);
            char cmd[1100]; if (in_n < 1000 && line_in(cmd, 0) == 1 && !strcmp(cmd, "stop")) quit = 1;
            step(id, pos++, 1);
        }
        for (int i = 0; i < talked; i++) { if (seen_n == 4096) { memmove(seen, seen + 2048, 2048 * 4); seen_n = 2048; } seen[seen_n++] = said[i]; }
        printf("end %d %.2f %.2f\n", talked, b - a, now() - b); fflush(stdout);
    }
    return 0;
}
