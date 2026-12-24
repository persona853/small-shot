/* The small part that has to speak C: FFmpeg decoding and pixel conversion.
 * Reading comes from Rust (rs_read/rs_seek), so FFmpeg never touches the network. */
#include <stdint.h>
#include <string.h>
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/channel_layout.h>
#include <libavutil/cpu.h>

int rs_read(void *stream, uint8_t *buf, int size);          /* >0 bytes, 0 end, -1 stop */
int64_t rs_seek(void *stream, int64_t pos, int whence_size); /* whence_size 1: return size */

typedef struct Dec {
    AVFormatContext *fmt;
    AVIOContext *io;
    AVCodecContext *ctx;
    AVPacket *pkt;
    AVFrame *frame;
    int stream, draining;
    double tb, start;
} Dec;

static int io_read(void *o, uint8_t *b, int n) {
    int r = rs_read(o, b, n);
    return r > 0 ? r : r == 0 ? AVERROR_EOF : AVERROR_EXIT;
}

static int64_t io_seek(void *o, int64_t pos, int whence) {
    whence &= ~AVSEEK_FORCE;
    if (whence == AVSEEK_SIZE) return rs_seek(o, 0, 1);
    if (whence == SEEK_CUR || whence == SEEK_END) return AVERROR(EINVAL);
    return rs_seek(o, pos, 0);
}

void dec_close(Dec *d) {
    if (!d) return;
    av_frame_free(&d->frame);
    av_packet_free(&d->pkt);
    avcodec_free_context(&d->ctx);
    if (d->fmt) avformat_close_input(&d->fmt);
    if (d->io) { av_freep(&d->io->buffer); avio_context_free(&d->io); }
    av_free(d);
}

Dec *dec_open(void *stream, int video) {
    av_log_set_level(AV_LOG_QUIET);
    /* FFmpeg hides SSE2 on Pentium M chips because MMX used to be quicker there, but most of
     * its MMX code is gone now, which would leave plain C. SSE2 is far better than that. */
    int cpu = av_get_cpu_flags();
    if (cpu & AV_CPU_FLAG_SSE2SLOW)
        av_force_cpu_flags((cpu & ~AV_CPU_FLAG_SSE2SLOW) | AV_CPU_FLAG_SSE2);
    Dec *d = av_mallocz(sizeof *d);
    uint8_t *buf = av_malloc(16384);
    if (!d || !buf) return NULL;
    d->io = avio_alloc_context(buf, 16384, 0, stream, io_read, NULL, io_seek);
    d->fmt = avformat_alloc_context();
    d->fmt->pb = d->io;
    if (avformat_open_input(&d->fmt, NULL, av_find_input_format("mp4"), NULL) < 0) goto fail;
    d->stream = -1;
    for (unsigned i = 0; i < d->fmt->nb_streams; i++) {
        AVStream *s = d->fmt->streams[i];
        enum AVMediaType want = video ? AVMEDIA_TYPE_VIDEO : AVMEDIA_TYPE_AUDIO;
        if (d->stream < 0 && s->codecpar->codec_type == want) d->stream = i;
        else s->discard = AVDISCARD_ALL;
    }
    if (d->stream < 0) goto fail;
    AVStream *s = d->fmt->streams[d->stream];
    const AVCodec *c = avcodec_find_decoder(s->codecpar->codec_id);
    if (!c || !(d->ctx = avcodec_alloc_context3(c))) goto fail;
    avcodec_parameters_to_context(d->ctx, s->codecpar);
    d->ctx->thread_count = 1;
    d->ctx->flags2 |= AV_CODEC_FLAG2_FAST;
    if (video) d->ctx->skip_loop_filter = AVDISCARD_NONREF;
    if (avcodec_open2(d->ctx, c, NULL) < 0) goto fail;
    d->pkt = av_packet_alloc();
    d->frame = av_frame_alloc();
    d->tb = av_q2d(s->time_base);
    d->start = s->start_time == AV_NOPTS_VALUE ? 0 : s->start_time * d->tb;
    return d;
fail:
    dec_close(d);
    return NULL;
}

double dec_duration(Dec *d) {
    AVStream *s = d->fmt->streams[d->stream];
    if (s->duration != AV_NOPTS_VALUE && s->duration > 0) return s->duration * d->tb;
    return d->fmt->duration > 0 ? d->fmt->duration / (double)AV_TIME_BASE : 0;
}

/* 1 = got a frame, 0 = the end, -1 = error or stopped */
int dec_next(Dec *d, double *pts) {
    for (;;) {
        int r = avcodec_receive_frame(d->ctx, d->frame);
        if (r == 0) {
            int64_t t = d->frame->best_effort_timestamp;
            *pts = t == AV_NOPTS_VALUE ? -1 : t * d->tb;
            return 1;
        }
        if (r == AVERROR_EOF) return 0;
        if (r != AVERROR(EAGAIN)) return -1;
        r = av_read_frame(d->fmt, d->pkt);
        if (r == AVERROR_EXIT || d->io->error == AVERROR_EXIT) return -1;
        if (r < 0) {
            if (d->draining) return 0;
            d->draining = 1;
            avcodec_send_packet(d->ctx, NULL);
            continue;
        }
        if (d->pkt->stream_index == d->stream) avcodec_send_packet(d->ctx, d->pkt);
        av_packet_unref(d->pkt);
    }
}

int dec_seek(Dec *d, double t) {
    d->draining = 0;
    d->io->eof_reached = 0;
    d->io->error = 0;
    int r = av_seek_frame(d->fmt, d->stream, (int64_t)(t / d->tb), AVSEEK_FLAG_BACKWARD);
    avcodec_flush_buffers(d->ctx);
    return r;
}

/* 0 normal, 1 also skip smoothing everywhere, 2 skip frames nothing depends on, 3 keyframes */
void dec_skip(Dec *d, int level) {
    d->ctx->skip_loop_filter = level ? AVDISCARD_ALL : AVDISCARD_NONREF;
    d->ctx->skip_frame = level == 3 ? AVDISCARD_NONKEY : level == 2 ? AVDISCARD_NONREF
                                                                     : AVDISCARD_DEFAULT;
}

void dec_size(Dec *d, int *w, int *h) {
    *w = d->ctx->width;
    *h = d->ctx->height;
}

int dec_rate(Dec *d) { return d->ctx->sample_rate; }

/* Copy the current picture into Y, V, U planes for the graphics chip. */
void dec_planes(Dec *d, uint8_t *dst, const int *pitch, const int *off, int w, int h, int swap) {
    AVFrame *f = d->frame;
    if (w > f->width) w = f->width;
    if (h > f->height) h = f->height;
    for (int p = 0; p < 3; p++) {
        int src = p == 0 ? 0 : swap ? 3 - p : p;
        int pw = p ? (w + 1) / 2 : w, ph = p ? (h + 1) / 2 : h;
        for (int y = 0; y < ph; y++)
            memcpy(dst + off[p] + y * pitch[p], f->data[src] + y * f->linesize[src], pw);
    }
}

/* Fallback when there is no Xv: scale and convert to RGB ourselves, with integer tables. */
static int32_t ty[256], trv[256], tgu[256], tgv[256], tbu[256];
static uint8_t clip[1024];

void dec_rgb(Dec *d, uint32_t *dst, int stride, int dw, int dh) {
    AVFrame *f = d->frame;
    if (!clip[1023]) {
        for (int i = 0; i < 256; i++) {
            ty[i] = 76309 * (i - 16) + 32768;
            trv[i] = 104597 * (i - 128);
            tgu[i] = -25675 * (i - 128);
            tgv[i] = -53279 * (i - 128);
            tbu[i] = 132201 * (i - 128);
        }
        for (int i = 0; i < 1024; i++) clip[i] = i < 384 ? 0 : i > 639 ? 255 : i - 384;
    }
    int sx = (f->width << 16) / dw, sy = (f->height << 16) / dh, prev = -1;
    for (int y = 0; y < dh; y++) {
        int v = y * sy >> 16;
        uint32_t *o = dst + y * stride;
        if (v == prev) { memcpy(o, o - stride, dw * 4); continue; }
        prev = v;
        const uint8_t *Y = f->data[0] + v * f->linesize[0];
        const uint8_t *U = f->data[1] + (v >> 1) * f->linesize[1];
        const uint8_t *V = f->data[2] + (v >> 1) * f->linesize[2];
        const uint8_t *c = clip + 384;
        for (int x = 0, fx = 0; x < dw; x++, fx += sx) {
            int i = fx >> 16, u = U[i >> 1], w = V[i >> 1], l = ty[Y[i]];
            o[x] = 0xff000000u | c[(l + trv[w]) >> 16] << 16
                 | c[(l + tgu[u] + tgv[w]) >> 16] << 8 | c[(l + tbu[u]) >> 16];
        }
    }
}

/* Current sound as 16-bit stereo. Returns samples per channel. */
int dec_pcm(Dec *d, int16_t *out, int max) {
    AVFrame *f = d->frame;
    int n = f->nb_samples < max ? f->nb_samples : max;
    if (f->format != AV_SAMPLE_FMT_FLTP) return 0;
    const float *l = (float *)f->extended_data[0];
    const float *r = f->ch_layout.nb_channels > 1 ? (float *)f->extended_data[1] : l;
    for (int i = 0; i < n; i++) {
        float a = l[i] * 32767.f, b = r[i] * 32767.f;
        out[2 * i] = a > 32767.f ? 32767 : a < -32768.f ? -32768 : (int16_t)a;
        out[2 * i + 1] = b > 32767.f ? 32767 : b < -32768.f ? -32768 : (int16_t)b;
    }
    return n;
}
