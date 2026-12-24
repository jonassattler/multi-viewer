# The folder of the AI

What the AI Chat of multi-viewer has, and what you want it to have.

| | |
|---|---|
| `knowledge/` | What it is to know: Markdown files, yours and those it wrote when you asked it to |
| `tools.json` | Which of its tools it can use, and which have to ask |
| `TOOLS.md` | What its tools are. Written anew by the viewer: changes in it are lost |
| `tools/` | Tools of your own, in Python |
| `chats/` | Your chats, one file each |
| `drafts/` | Scripts it wrote that you did not save, by kind and chat |
| `scratch/` | Where it runs Python: one folder for each chat |

Drafts and scratch folders are deleted with their chat, and those of chats that are not kept after a week.

## Knowledge

Write down whatever helps: how files are usually handled, what abbreviations mean, which channels to look at first, which limits hold. One file for each subject is best, with a name and a first line that say what it is about: the AI is given short ones in full when a chat begins, and of the others the names and the first lines, and reads those that may matter. With `"read_knowledge": "ask"` in `tools.json` it is given only names and first lines.

```markdown
# Names of the signals of the test bench

- `n_mot` is the speed of the engine, in 1/min. Below 600 it is not running.
- `p_oil` is not to fall under 1.5 bar while it runs.
```

"Remember that …" in the chat has the AI write into one of them. It shows you what, and asks first.

## tools.json

For each tool one of these:

- `"default"`: what you chose in the menu beside the model decides
- `"off"`: the AI does not know of it
- `"ask"`: it asks every time
- `"allow"`: it never asks

A tool of your own is called `my_` and its name here, as `"my_part": "allow"`.

It is read when a chat begins, but for `"ask"` and `"allow"`, which count at once.

## Tools of your own

A Python file in `tools/`. It runs in a process of its own, with the Python that is set in Options > Post Processing, whenever the AI calls it:

```python
"""Looks up a part number in our list. Returns its name and its supplier."""

NAME = "part"

def run(number: str, year: int = 2026):
    return {"name": "...", "supplier": "..."}
```

The AI calls it `my_part`. The docstring says when to use it, and is all that the AI knows of it besides the names, the types and the defaults of what `run` takes. What it returns is given to the AI: a text, or anything that can be written as JSON. An exception is told as well, and what it prints is not. It can write files: it runs in the scratch folder of the chat. Files that begin with `_` are left out: import what several tools need from those.

Such a tool is code: "Ask before running code" is for it, too.
