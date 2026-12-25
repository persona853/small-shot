"""Asks the untrained model normal questions and writes its answers the way Meh writes. So he keeps what he already knew.
python3 extra.py base_folder"""
import json, re, sys, torch
from tokenizers import Tokenizer
from transformers import LlamaForCausalLM
THINGS = 'cats,dogs,horses,birds,fish,sharks,whales,bees,ants,trees,flowers,mushrooms,mountains,rivers,oceans,deserts,islands,volcanoes,rain,snow,wind,thunder,the moon,the sun,stars,comets,galaxies,robots,cars,trains,planes,boats,bikes,bridges,castles,cities,villages,schools,libraries,museums,books,poems,songs,guitars,pianos,drums,movies,theater,painting,photography,bread,cheese,rice,soup,chocolate,ice cream,apples,lemons,tea,honey,salt,pepper,cooking,gardening,running,swimming,football,tennis,chess,puzzles,video games,sleep,dreams,memory,friendship,family,happiness,patience,courage,time,money,work,holidays,summer,winter,autumn,spring,maps,clocks,keys,doors,windows,chairs,lamps,mirrors,pens,paper,glass,wood,metal,gold,electricity,magnets,batteries,computers,keyboards,the internet,science,mathematics,history,language,ancient rome,ancient egypt,vikings,knights,pirates,dinosaurs,fossils,islands,farms,forests,penguins,elephants,lions,rabbits,turtles,snakes,spiders,butterflies'.split(',')
ASK = ['tell me about {}', 'what do you know about {}', 'why do people like {}', 'what is special about {}']
MORE = ['how do i make new friends', 'how do i learn faster', 'how can i sleep better', 'how do i stay focused', 'how do i save money', 'how do i make tea', 'how do i clean a keyboard', 'how do i grow tomatoes', 'how do i write a good story', 'how do i start running', 'give me an idea for a story', 'give me an idea for a game', 'give me an idea for a weekend', 'describe a forest', 'describe a rainy day', 'describe a small town', 'what makes a good friend', 'what makes a good book', 'why is sleep important', 'why do we need trees', 'why do cats purr', 'why do birds sing', 'why do leaves change color', 'why is laughing healthy', 'how does a bike work', 'how does a fridge work', 'how does a plane fly', 'how does a battery work', 'how does rain form', 'how does a camera work']


def his_way(t):
    t = re.sub(r'\s+', ' ', re.sub(r'[*#`_]', '', t.split('\n\n')[0])).strip()
    s = re.findall(r'[^.!?]+[.!?]', t)
    if not s: return None
    out = s[0].strip()
    if len(s) > 1 and len((out + s[1]).split()) <= 26: out += ' ' + s[1].strip()
    if len(out.split()) > 30 or len(out.split()) < 4 or re.search(r"[^\x20-\x7e]|\bAI\b|SmolLM|Hugging|assistant|language model|:", out): return None
    return re.sub(r"(^|[\s(\"-])([a-z])", lambda m: m.group(1) + m.group(2).upper(), out)


if __name__ == '__main__':
    b = sys.argv[1]; tok = Tokenizer.from_file(b + '/tokenizer.json'); m = LlamaForCausalLM.from_pretrained(b, dtype=torch.float32).eval()
    torch.manual_seed(3); qs = [ASK[i % 4].format(x) for i, x in enumerate(THINGS)] + MORE; out = []
    for q in qs:
        x = torch.tensor([tok.encode(f'<|im_start|>system\nAnswer in one or two short sentences.<|im_end|>\n<|im_start|>user\n{q}<|im_end|>\n<|im_start|>assistant\n', add_special_tokens=False).ids])
        with torch.no_grad(): y = m.generate(x, attention_mask=torch.ones_like(x), max_new_tokens=60, do_sample=True, temperature=.4, top_p=.9, repetition_penalty=1.1, eos_token_id=tok.token_to_id('<|im_end|>'), pad_token_id=0)
        a = his_way(tok.decode(y[0, x.shape[1]:].tolist()))
        if a: out.append([q, a])
    json.dump(out, open('extra.json', 'w'), indent=0); print(len(out), 'of', len(qs), 'kept'); [print(' ', q, '>', a) for q, a in out[:12]]
