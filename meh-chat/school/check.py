"""Compares the engine with the real implementation: same scores? same tokens?"""
import subprocess, sys
import numpy as np, torch
from tokenizers import Tokenizer
from transformers import LlamaForCausalLM
folder, meh, brain = sys.argv[1:4]
run = brain.split()
t = Tokenizer.from_file(folder + '/tokenizer.json')
texts = ["hi", "yo whats up??", "I'm hungry, it's 12:45 and I've 3 apples.", "  two  blanks ", "line one\nline two\n\n  three", "perché è così? città, più, ñandú", "a+b=c (x*7) [battery 37% charging]", "I Am Not Slow. I Am Building Suspense.", "don't you'll we're he'd 'quoted' it's'", "smile 😀 → ok… “yes”", "tab\there  \n x", "user\n", "ends with space ", "1 2 3", "wth is this bs lol!!!"]
bad = 0
for s in texts:
    a = t.encode(s, add_special_tokens=False).ids
    b = [int(v) for v in subprocess.run(run + [meh, '--ids', s], capture_output=True, text=True).stdout.split()]
    if a != b: bad += 1; print('DIFFERENT', repr(s), '\n  real', [t.id_to_token(i) for i in a], '\n  mine', [t.id_to_token(i) for i in b])
print('texts cut the same way:', len(texts) - bad, 'of', len(texts))
m = LlamaForCausalLM.from_pretrained(folder, dtype=torch.float32).eval()
ids = t.encode("I have one gigabyte. Bow. What time is it now?", add_special_tokens=False).ids
with torch.no_grad(): real = m(torch.tensor([ids])).logits[0, -1].numpy()
mine = np.frombuffer(subprocess.run(run + [meh, '--logits'] + [str(i) for i in ids], capture_output=True).stdout, '<f4')
print('scores: correlation %.6f, biggest difference %.4f (spread %.3f), same first choice: %s' % (np.corrcoef(real, mine)[0, 1], np.abs(real - mine).max(), real.std(), real.argmax() == mine.argmax()))
print('top 5 real', real.argsort()[::-1][:5], 'mine', mine.argsort()[::-1][:5])
