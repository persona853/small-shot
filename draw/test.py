"""What is this model made of? Prints the plan of every part."""
import json, os, sys
import torch
from diffusers import StableDiffusionPipeline
from huggingface_hub import hf_hub_download
out = sys.argv[1]; os.makedirs(out, exist_ok=True)
repo = 'IDKiro/sdxs-512-dreamshaper'
pipe = StableDiffusionPipeline.from_pretrained(repo, torch_dtype=torch.float32, safety_checker=None)
with open(f'{out}/plan.txt', 'w') as f:
    print(open(hf_hub_download(repo, 'README.md')).read(), file=f)
    for k in ('unet', 'vae', 'scheduler'):
        print(k, json.dumps(dict(getattr(pipe, k).config), default=str, indent=0), file=f)
    print('text', pipe.text_encoder.config, file=f)
    print('tokenizer', pipe.tokenizer, file=f)
    for k in ('unet', 'text_encoder', 'vae'):
        print('=====', k, file=f)
        for n, p in getattr(pipe, k).state_dict().items():
            print(n, tuple(p.shape), file=f)
    print(pipe.unet, file=f)
    print(pipe.vae.decoder, file=f)
