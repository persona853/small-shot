"""Packs the drawing model (SDXS-512-DreamShaper) into one file for his engine:  python art.py art.meh [folder for test pictures]
The model and its license: see the readme.

Every big table becomes 8 bit numbers with one scale per row. Pictures are stored pixel by pixel (all channels of a
pixel next to each other), so the 3x3 tables are turned around to match. The clock of the model never moves (he draws
in one step), so everything that depends on it is worked out here and only the result is saved."""
import os, struct, sys
import numpy as np
import torch
from diffusers import StableDiffusionPipeline

REPO = 'IDKiro/sdxs-512-dreamshaper'


class Out:
    def __init__(self, name): self.f = open(name, 'wb')
    def raw(self, b): self.f.write(b)
    def ints(self, *v): self.raw(struct.pack(f'<{len(v)}I', *v))
    def align(self, n=64): self.raw(b'\0' * (-self.f.tell() % n))
    def floats(self, t): self.align(); self.raw(np.asarray(t, dtype='<f4').tobytes())

    def table(self, w, bias=None):
        """rows x cols numbers, the cols filled up to a multiple of 8. They are cut into stripes of 256 cols, all
        rows of one stripe after the other: that is the order in which his engine wants them"""
        w = w.detach().float().numpy()
        runs = 3 if w.ndim == 4 and w.shape[2] == 3 else 1
        if w.ndim == 4:                                  # out, in, y, x  ->  out, y, x, in
            pad = -w.shape[1] % 8
            w = np.pad(w, ((0, 0), (0, pad), (0, 0), (0, 0))).transpose(0, 2, 3, 1)
        w = w.reshape(w.shape[0], -1)
        assert w.shape[1] % 8 == 0
        s = np.maximum(np.abs(w).max(1), 1e-12) / 127
        q = np.clip(np.rint(w / s[:, None]), -127, 127).astype(np.int8)
        self.ints(w.shape[0], w.shape[1])
        self.align()
        for run in np.split(q, runs, axis=1):
            for at in range(0, run.shape[1], 256):
                self.raw(run[:, at:at + 256].tobytes())
        self.floats(s)
        self.floats(np.zeros(w.shape[0]) if bias is None else bias.detach().float().numpy())


def pack(pipe, name):
    o, u, t, v = Out(name), pipe.unet, pipe.text_encoder.text_model, pipe.vae.decoder
    o.raw(b'MEHART1\0')
    # ------------------------------------------------ words
    tok = pipe.tokenizer
    vocab, merges = tok.encoder, sorted(tok.bpe_ranks.items(), key=lambda kv: kv[1])
    end = tok.eos_token_id; pad = tok.pad_token_id; start = tok.bos_token_id
    o.ints(len(merges), len(vocab), start, end, pad)
    o.ints(*[vocab[tok.byte_encoder[b]] for b in range(256)])
    o.ints(*[vocab[tok.byte_encoder[b] + '</w>'] for b in range(256)])
    for (a, b), _ in merges:
        o.ints(vocab[a], vocab[b], vocab[a + b])
    o.table(t.embeddings.token_embedding.weight)
    o.floats(t.embeddings.position_embedding.weight.detach().numpy())
    for l in t.encoder.layers:
        a = l.self_attn
        for n in (l.layer_norm1, l.layer_norm2):
            o.floats(n.weight.detach().numpy()); o.floats(n.bias.detach().numpy())
        for m in (a.q_proj, a.k_proj, a.v_proj, a.out_proj, l.mlp.fc1, l.mlp.fc2):
            o.table(m.weight, m.bias)
    o.floats(t.final_layer_norm.weight.detach().numpy()); o.floats(t.final_layer_norm.bias.detach().numpy())
    # ------------------------------------------------ the one step:  picture = a * noise + b * answer
    s = pipe.scheduler; s.set_timesteps(1)
    step = s.timesteps[0]
    one, zero = torch.ones(1, 1, 1, 1), torch.zeros(1, 1, 1, 1)
    a = s.step(zero, step, one).prev_sample.item()
    s.set_timesteps(1)
    b = s.step(one, step, zero).prev_sample.item()
    k = pipe.vae.config.scaling_factor
    print('step', step.item(), 'a', a, 'b', b, 'scale', k, 'noise', float(s.init_noise_sigma))
    o.floats([a / k, b / k])
    # ------------------------------------------------ painting
    emb = u.time_embedding(u.time_proj(step[None]).float())
    act = torch.nn.functional.silu(emb)
    norm = lambda n: (o.floats(n.weight.detach().numpy()), o.floats(n.bias.detach().numpy()))

    def res(r):
        norm(r.norm1); o.table(r.conv1.weight, r.conv1.bias)
        o.floats(r.time_emb_proj(act)[0].detach().numpy())
        norm(r.norm2); o.table(r.conv2.weight, r.conv2.bias)
        o.ints(int(r.conv_shortcut is not None))
        if r.conv_shortcut is not None:
            o.table(r.conv_shortcut.weight, r.conv_shortcut.bias)

    def look(x):
        norm(x.norm); o.table(x.proj_in.weight, x.proj_in.bias)
        b = x.transformer_blocks[0]
        for n, at in ((b.norm1, b.attn1), (b.norm2, b.attn2)):
            norm(n)
            o.table(at.to_q.weight); o.table(at.to_k.weight); o.table(at.to_v.weight); o.table(at.to_out[0].weight, at.to_out[0].bias)
        norm(b.norm3)
        o.table(b.ff.net[0].proj.weight, b.ff.net[0].proj.bias); o.table(b.ff.net[2].weight, b.ff.net[2].bias)
        o.table(x.proj_out.weight, x.proj_out.bias)

    o.table(u.conv_in.weight, u.conv_in.bias)
    for d in u.down_blocks:
        res(d.resnets[0])
        o.ints(int(hasattr(d, 'attentions')))
        if hasattr(d, 'attentions'): look(d.attentions[0])
        o.ints(int(d.downsamplers is not None))
        if d.downsamplers is not None: o.table(d.downsamplers[0].conv.weight, d.downsamplers[0].conv.bias)
    for d in u.up_blocks:
        has = hasattr(d, 'attentions')
        for i, r in enumerate(d.resnets):
            res(r); o.ints(int(has))
            if has: look(d.attentions[i])
        o.ints(int(d.upsamplers is not None))
        if d.upsamplers is not None: o.table(d.upsamplers[0].conv.weight, d.upsamplers[0].conv.bias)
    norm(u.conv_norm_out); o.table(u.conv_out.weight, u.conv_out.bias)
    # ------------------------------------------------ pixels
    for l in v.layers:
        if isinstance(l, torch.nn.Conv2d): o.ints(1); o.table(l.weight, l.bias)
        elif hasattr(l, 'conv'):
            assert isinstance(l.skip, torch.nn.Identity)
            o.ints(2)
            for c in (l.conv[0], l.conv[2], l.conv[4]): o.table(c.weight, c.bias)
        elif isinstance(l, torch.nn.Upsample): o.ints(3)
        elif isinstance(l, torch.nn.ReLU): o.ints(4)
        else: raise SystemExit(f'what is {l}')
    o.ints(0)
    print('size', o.f.tell()); o.f.close()


def rough(pipe, bits):
    """the same rounding as in the file and in his engine, to see what it does to the pictures"""
    top = 2 ** (bits - 1) - 1
    def hook(mod, a):
        x = a[0]
        s = x.abs().amax().clamp_min(1e-9) / top
        return ((x / s).round() * s,) + a[1:]
    for part in (pipe.unet, pipe.text_encoder, pipe.vae.decoder):
        for m in part.modules():
            if isinstance(m, (torch.nn.Conv2d, torch.nn.Linear)):
                w = m.weight.data
                s = (w.flatten(1).abs().amax(1).clamp_min(1e-12) / 127).view(-1, *[1] * (w.dim() - 1))
                m.weight.data = (w / s).round() * s
                m.register_forward_pre_hook(hook)


if __name__ == '__main__':
    pipe = StableDiffusionPipeline.from_pretrained(REPO, torch_dtype=torch.float32, safety_checker=None)
    pipe.set_progress_bar_config(disable=True)
    pack(pipe, sys.argv[1])
    if len(sys.argv) > 2:
        os.makedirs(sys.argv[2], exist_ok=True)
        asks = ['a photo of a cute orange cat sitting on a couch, detailed fur', 'a small old laptop with a golden crown', 'a red dragon over a castle at night']
        for name in ('original', 'packed'):
            if name == 'packed': rough(pipe, 14)
            with torch.no_grad():                        # the numbers in between, to check the engine
                ids = pipe.tokenizer(asks[0], padding='max_length', max_length=77, truncation=True, return_tensors='pt').input_ids
                words = pipe.text_encoder(ids)[0]
                noise = torch.randn(1, 4, 32, 32, generator=torch.Generator().manual_seed(2))
                plan = pipe.unet(noise, pipe.scheduler.timesteps[0], words).sample
            for k, v in (('ids', ids[0]), ('words', words[0]), ('noise', noise[0].permute(1, 2, 0)), ('plan', plan[0].permute(1, 2, 0))):
                v.numpy().astype('<u4' if k == 'ids' else '<f4').tofile(f'{sys.argv[2]}/{name}.{k}')
            for i, a in enumerate(asks):
                for size in (256, 384, 512):
                    for seed in (1, 2):
                        im = pipe(a, num_inference_steps=1, guidance_scale=0, height=size, width=size, generator=torch.Generator().manual_seed(seed)).images[0]
                        im.save(f'{sys.argv[2]}/{i}-{size}-{seed}-{name}.png')
