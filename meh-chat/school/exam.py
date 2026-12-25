"""Lets him answer a few things he has never heard. python3 exam.py ../mehchat ../model.meh"""
import subprocess, sys
Q = ['hi', 'who are you', 'yo why are you so slow bro', 'tell me something about penguins', 'my cat is sitting on you', 'how is your battery [battery 43% charging]', 'hows the battery [battery 8% not charging]', 'whats 23*4 [math 23*4 = 92]',
     'what time is it [time 01:17 night]', 'open pingus [opened Pingus]', 'open fortnite [cannot find Fortnite]', 'what is the capital of italy', 'why is the sky blue', 'i am sad today', 'i just won a chess game', 'do you know what a banana is', 'write a poem about rain',
     'are you better than my phone', 'what should i do tomorrow', 'my friend has a new laptop', 'can you sing', 'what is a tree', 'i think linux is hard', 'say something nice', 'how much ram do you use [memory 612 of 989 MB used]', 'what do you think about pizza', 'whats your plan for the weekend', 'im gonna turn you off', 'lol', 'thank you meh']
print(subprocess.run([sys.argv[1], sys.argv[2], '--terminal'], input=''.join('/new\n' + q + '\n' for q in Q), capture_output=True, text=True, errors='replace').stdout.replace('\nyou: \nyou: ', '\nyou: '))
