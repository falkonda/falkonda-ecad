# Work with an AI and watch it

You don't need an AI: Falkonda places and routes without one. But if you use one, such as Claude, it can work on the
design that is open in front of you. You see each change as it happens, and you can look around and work on it
yourself meanwhile.

![An AI has moved two parts: they shine on the board, and the step is in the list](../pictures/work-with-an-ai.webp)

There are two kinds of AI programs, and the first needs next to nothing from you:

| Your AI | What to do |
| --- | --- |
| It can run commands: Claude Code, Codex, Gemini CLI, Cursor | Nothing, or once `ecad skill --install`, and it knows all commands of Falkonda. Tell it what to make, [see below](#an-ai-that-runs-commands) |
| It only chats: Claude Desktop, ChatGPT | Connect it once, [see below](#an-ai-that-only-chats) |

## An AI that runs commands

Run `ecad skill --install` once: it teaches the AI programs on this computer how Falkonda is used. Start them again, and write,
for example: "Make a small lamp with an LED and a battery plug, and show it to me in Falkonda."

- `ecad show FILE` puts the design into the window of Falkonda, and starts Falkonda if it is closed.
- From then on you see each change as soon as the AI writes it. The same goes for a design that you opened yourself.
- Did you change something that is not saved when the AI writes the file? Then you are asked which of the two to keep.
- Such an AI works on the files of your computer by itself, so Falkonda cannot stop it. Stop it in its own program.

## An AI that only chats

- It sees and changes only the design that is open, and only after you allow it. Nothing else in Falkonda. It can also begin a
  new design, or open one for you.
- Only programs on your own computer can ask. You are asked again for each design.
- Falkonda sends nothing to the internet. **What the AI program looks at, it may send to its maker.** Don't let it
  into a design that nobody else may see.
- An AI makes mistakes. Look through what it did, as you would with your own work.

To connect it, once for each AI program:

1. Open any design and press the star at the top right. It is under *More → Work with an AI*, too.
2. Press **Let an AI in**.
3. Press **Connect** beside your AI program. Claude Code, Claude Desktop, Codex, Gemini CLI and Cursor are in the list if
   you have them. For any other program that speaks MCP, press **Copy the setup** and add it there.
4. Start your AI program again if it was open.
5. Write there what you want, such as "Look at the design that is open in Falkonda and tell me what you see", or "Make a
   new board in Falkonda: a lamp with an LED".
6. Falkonda says who wants to work on this design. Press **Allow**.

## Watch it

What the AI changes shines for some seconds, and the list says in plain words what it did.

- If you see the whole design, you go on to see all of it while it grows. If you look at one place, your view
  stays there.
- Tick **Follow the AI** to be taken to each change. As soon as you move the view yourself, that ends.
- Click a step in the list to go there and see it shine again.
- What you select can be meant by "these parts" when you write to the AI.
- While you move something or draw, the AI waits until you are done.

## Stay in charge

- `Ctrl Z` takes its steps back like your own. Or click a step and press **Take this back**. If changes of your own would go
  too, it says so first.
- Tick **Wait for my OK after each step**, and nothing from a connected AI goes on until you press **Keep** or **Take back**.
- **Stop** ends the work of a connected AI at once, and **Go on** lets it work again.
- **Let no AI in** closes the door. Then no program can reach your design.

## If it does not work

- *The AI says that no design is open to it:* press **Let an AI in** in the window with your design.
- *The AI does not know Falkonda:* start the AI program again, then look whether it says *Connected* in the list.
- *You see no question:* another panel may be in its place. Press the star.

An AI can work without a window, too: see [Commands and scripts](commands.md#with-a-language-model).
