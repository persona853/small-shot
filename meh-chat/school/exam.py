"""Lets him answer a few things he has never heard. python3 exam.py ../brain ../model.meh"""
import subprocess, sys, time
Q = ['hi', 'who are you', 'yo why are you so slow bro', 'tell me something about penguins', 'my cat is sitting on you', 'how is your battery [battery 43% charging]', 'hows the battery [battery 8% not charging]', 'whats 23*4 [math 23*4 = 92]',
     'what time is it [time 01:17 night]', 'open pingus [opened Pingus]', 'open fortnite [cannot find Fortnite]', 'what is the capital of italy', 'why is the sky blue', 'i am sad today', 'i just won a chess game', 'do you know what a banana is', 'write a poem about rain',
     'are you better than my phone', 'what should i do tomorrow', 'my friend has a new laptop', 'can you sing', 'what is a tree', 'i think linux is hard', 'say something nice', 'how much ram do you use [memory 612 of 989 MB used]', 'what do you think about pizza', 'whats your plan for the weekend', 'im gonna turn you off', 'lol', 'thank you meh']
p = subprocess.Popen(sys.argv[1:3], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, errors='replace')
p.stdout.readline(); words = 0; t0 = time.time()
for q in Q:
    p.stdin.write('new\nsay ' + q + '\n'); p.stdin.flush(); a = ''
    for l in p.stdout:
        if l.startswith('w '): a += l[2:-1]; words += 1
        elif l.startswith('end'): break
    print('you:', q); print('meh:', a.strip()); print()
p.stdin.write('bye\n'); p.stdin.flush(); print('%.1f pieces a second here' % (words / (time.time() - t0)))
