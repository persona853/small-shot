"""python3 train.py base_model_folder out_folder [rounds] [minutes]"""
import json, math, os, random, sys, time
import torch
from tokenizers import Tokenizer
from transformers import LlamaForCausalLM
import data

base, out = sys.argv[1:3]; rounds = float(sys.argv[3]) if len(sys.argv) > 3 else 6; limit = float(sys.argv[4]) * 60 if len(sys.argv) > 4 else 9e9
random.seed(7); torch.manual_seed(7); torch.set_num_threads(os.cpu_count())
tok = Tokenizer.from_file(base + '/tokenizer.json')
S, E = tok.token_to_id('<|im_start|>'), tok.token_to_id('<|im_end|>')
enc = lambda t: tok.encode(t, add_special_tokens=False).ids
user, him, nl = enc('user\n'), enc('assistant\n'), enc('\n')


def ids(talk):
    x, y = [], []
    for q, a in talk:
        if x: x += nl; y += [-100] * len(nl)
        p = [S] + user + enc(q) + [E] + nl + [S] + him; r = enc(a) + [E]
        x += p + r; y += [-100] * len(p) + r
    return x[:320], y[:320]


extra = json.load(open('extra.json')) if os.path.exists('extra.json') else []
lines = data.Lines(extra)
m = LlamaForCausalLM.from_pretrained(base, dtype=torch.float32); m.train(); m.config.use_cache = False
decay = [p for p in m.parameters() if p.dim() > 1]; rest = [p for p in m.parameters() if p.dim() == 1]
top = 1.2e-4
opt = torch.optim.AdamW([{'params': decay, 'weight_decay': 0.02}, {'params': rest, 'weight_decay': 0}], lr=top, betas=(.9, .98))
MANY = 900                                                      # tokens in one step
per = sum(len(ids(t)[0]) for t in lines.round()); total = int(per * rounds / (MANY * .85)); print('tokens a round', per, 'steps', total, flush=True)
bag, step, t0, seen = [], 0, time.time(), []


def batches():
    while True:
        pool = sorted((ids(t) for t in lines.round()), key=lambda v: len(v[0]) + random.random() * 12)
        pack, packs = [], []
        for v in pool:
            if pack and len(v[0]) * (len(pack) + 1) > MANY: packs.append(pack); pack = []
            pack.append(v)
        packs.append(pack); random.shuffle(packs); yield from packs


for pack in batches():
    spent = time.time() - t0; f = max(step / total, spent / limit)
    if f >= 1: break
    for g in opt.param_groups: g['lr'] = top * min(1, (step + 1) / 25) * (.08 + .92 * .5 * (1 + math.cos(math.pi * f)))
    n = max(len(a) for a, _ in pack)
    x = torch.tensor([a + [E] * (n - len(a)) for a, _ in pack]); y = torch.tensor([b + [-100] * (n - len(b)) for _, b in pack])
    mask = torch.tensor([[1] * len(a) + [0] * (n - len(a)) for a, _ in pack])
    h = m.model(input_ids=x, attention_mask=mask).last_hidden_state[:, :-1]; t = y[:, 1:]
    pick = t != -100
    loss = torch.nn.functional.cross_entropy(m.lm_head(h[pick]), t[pick])
    opt.zero_grad(); loss.backward(); torch.nn.utils.clip_grad_norm_(m.parameters(), 1.0); opt.step()
    seen.append(loss.item()); step += 1
    if step % 20 == 0: print(f'step {step}/{total}  loss {sum(seen[-20:]) / 20:.3f}  {spent / 60:.1f} min', flush=True)
m.config.use_cache = True; m.save_pretrained(out); import shutil; shutil.copy(base + '/tokenizer.json', out); print('done', step, f'{(time.time() - t0) / 60:.1f} min')
