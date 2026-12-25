"""Turns a Hugging Face Llama style model folder into one .meh file for brain.c

    python3 export.py model_folder out.meh [memory_in_tokens]
"""
import glob
import json
import os
import struct
import sys

import numpy as np
from safetensors import safe_open

GROUP = 64


def unicode_bytes():
    """GPT-2 writes every byte as a visible letter. This is the way back."""
    keep = list(range(33, 127)) + list(range(161, 173)) + list(range(174, 256))
    out, n = {chr(b): b for b in keep}, 0
    for b in range(256):
        if b not in keep:
            out[chr(256 + n)] = b
            n += 1
    return out


def main(folder, out, ctx=768):
    conf = json.load(open(os.path.join(folder, 'config.json')))
    tok = json.load(open(os.path.join(folder, 'tokenizer.json')))
    theta = conf.get('rope_theta') or (conf.get('rope_parameters') or {}).get('rope_theta') or 10000.0
    w = {}
    for f in glob.glob(os.path.join(folder, '*.safetensors')):
        with safe_open(f, 'pt') as s:
            for k in s.keys():
                w[k] = s.get_tensor(k).float().numpy()
    vocab = conf['vocab_size']
    ids = dict(tok['model']['vocab'])
    special = {a['content']: a['id'] for a in tok.get('added_tokens', [])}
    back = unicode_bytes()
    words = [b''] * vocab
    for t, i in ids.items():
        if i < vocab and t not in special:
            words[i] = bytes(back[c] for c in t if c in back)
    byte_id = [0] * 256
    for ch, b in back.items():
        byte_id[b] = ids.get(ch, 0)
    merges = []
    for m in tok['model']['merges']:
        a, b = m.split(' ') if isinstance(m, str) else m
        if a in ids and b in ids and a + b in ids:
            merges.append((ids[a], ids[b], ids[a + b]))
    digits = 'individual_digits": true' in json.dumps(tok.get('pre_tokenizer'))
    f = open(out, 'wb')

    def pad(n):
        f.write(b'\0' * (-f.tell() % n))

    def vec(name):
        pad(64)
        f.write(w[name].astype('<f4').tobytes())

    def mat(name):
        m = w[name]
        g = m.reshape(m.shape[0], -1, GROUP)
        s = np.abs(g).max(-1) / 127.0
        s[s == 0] = 1e-12
        # try a few slightly smaller scales, the best one loses less
        best, err = s.copy(), None
        for f_ in (1.0, 0.95, 0.9, 0.85):
            q = np.clip(np.rint(g / (s * f_)[..., None]), -127, 127)
            e = ((q * (s * f_)[..., None] - g) ** 2).sum(-1)
            if err is None:
                err = e
            else:
                better = e < err
                best[better], err[better] = (s * f_)[better], e[better]
        q = np.clip(np.rint(g / best[..., None]), -127, 127).astype(np.int8)
        pad(64)
        f.write(q.tobytes())
        pad(64)
        f.write(best.astype('<f4').tobytes())

    f.write(b'MEHBRN1\0')
    f.write(struct.pack('<11i2f', conf['hidden_size'], conf['intermediate_size'], conf['num_hidden_layers'],
                        conf['num_attention_heads'], conf['num_key_value_heads'], vocab, ctx, len(merges),
                        special.get('<|im_start|>', 1), special.get('<|im_end|>', 2), int(digits),
                        theta, conf['rms_norm_eps']))
    for b in words:
        f.write(struct.pack('<H', len(b)) + b)
    pad(4)
    f.write(struct.pack('<256i', *byte_id))
    f.write(np.array(merges, '<i4').reshape(-1, 3).tobytes())
    mat('model.embed_tokens.weight')
    for i in range(conf['num_hidden_layers']):
        p = f'model.layers.{i}.'
        vec(p + 'input_layernorm.weight')
        for n in ('q', 'k', 'v', 'o'):
            mat(p + f'self_attn.{n}_proj.weight')
        vec(p + 'post_attention_layernorm.weight')
        mat(p + 'mlp.gate_proj.weight')
        mat(p + 'mlp.up_proj.weight')
        mat(p + 'mlp.down_proj.weight')
    vec('model.norm.weight')
    pad(64)
    f.close()
    print(out, round(os.path.getsize(out) / 1e6, 1), 'MB')


if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 768)
