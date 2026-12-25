"""Can he draw? One step, two sizes, one cat. Also counts the work, and draws again in 8 bit."""
import json, os, sys, time, copy
import torch
from diffusers import StableDiffusionPipeline
from torch.utils.flop_counter import FlopCounterMode

out = sys.argv[1]; os.makedirs(out, exist_ok=True)
MODELS = {'dream': 'IDKiro/sdxs-512-dreamshaper', 'sdxs09': 'IDKiro/sdxs-512-0.9'}
PROMPTS = {'cat': 'a photo of a cute orange cat sitting on a couch, detailed fur',
           'laptop': 'a small old black laptop wearing a golden crown, digital art'}
SIZES = [512, 256]
notes = {}


def eight_bit(pipe):
    """weights and inputs of every big layer rounded to 8 bit, the way his engine would do it"""
    for part in (pipe.unet, pipe.text_encoder, pipe.vae.decoder):
        for m in part.modules():
            if isinstance(m, (torch.nn.Conv2d, torch.nn.Linear)):
                w = m.weight.data
                s = w.flatten(1).abs().amax(1).clamp_min(1e-9) / 127
                s = s.view(-1, *[1] * (w.dim() - 1))
                m.weight.data = (w / s).round() * s

                def rough(mod, a):
                    x = a[0]
                    t = (x.abs().amax(-1, keepdim=True) if x.dim() == 3 else x.abs().amax()).clamp_min(1e-9) / 127
                    return ((x / t).round() * t,) + a[1:]
                m.register_forward_pre_hook(rough)


def draw(pipe, prompt, size, seed):
    g = torch.Generator().manual_seed(seed)
    t = time.time()
    im = pipe(prompt, num_inference_steps=1, guidance_scale=0, height=size, width=size, generator=g).images[0]
    return im, time.time() - t


for name, repo in MODELS.items():
    try:
        pipe = StableDiffusionPipeline.from_pretrained(repo, torch_dtype=torch.float32, safety_checker=None)
        pipe.set_progress_bar_config(disable=True)
        n = notes[name] = {'params_millions': {k: round(sum(p.numel() for p in getattr(pipe, k).parameters()) / 1e6, 1)
                                               for k in ('text_encoder', 'unet', 'vae')}}
        for size in SIZES:
            work = {}
            ids = pipe.tokenizer('a cat', padding='max_length', max_length=pipe.tokenizer.model_max_length, return_tensors='pt').input_ids
            with torch.no_grad():
                with FlopCounterMode(display=False) as f:
                    e = pipe.text_encoder(ids)[0]
                work['words'] = f.get_total_flops() / 2e9
                x = torch.randn(1, 4, size // 8, size // 8)
                with FlopCounterMode(display=False) as f:
                    pipe.unet(x, 999, e)
                work['painting'] = f.get_total_flops() / 2e9
                with FlopCounterMode(display=False) as f:
                    pipe.vae.decode(x)
                work['pixels'] = f.get_total_flops() / 2e9
            n[f'billion_multiplications_{size}'] = {k: round(v, 1) for k, v in work.items()} | {'all': round(sum(work.values()), 1)}
        for mode in ('full', '8bit'):
            if mode == '8bit':
                eight_bit(pipe)
            for what, prompt in PROMPTS.items():
                for size in SIZES:
                    for seed in (1, 2, 3, 4) if what == 'cat' else (1, 2):
                        im, s = draw(pipe, prompt, size, seed)
                        im.save(f'{out}/{name}-{mode}-{what}-{size}-{seed}.png')
                    n[f'seconds_here_{mode}_{size}'] = round(s, 2)
        del pipe
    except Exception as e:
        notes[name] = notes.get(name, {}) | {'error': repr(e)[:600]}
    json.dump(notes, open(f'{out}/notes.json', 'w'), indent=1)
print(json.dumps(notes, indent=1))
