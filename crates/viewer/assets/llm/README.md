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

Write down whatever a new colleague would have to be told: what names and abbreviations mean, what is done with a signal before a value is read from it, the steps of the usual evaluation, which limits hold, what is special in some places or at some times, which sensors are wrong, and when a recording is not valid. The AI goes by that without being asked to, and says in its answer which rules it went by. What you say in the chat goes before what is written here.

When you ask something, the AI is given every file in full that names what is open: how the names of your files begin, as `TB_`, or signals, as `n_mot`, or `DMS` for `DMS_3` and `DMS_4`. The files in the same subfolder come with it, up to about 24,000 characters in all. The chat says below your question which they were. So write in each file for which files or signals it holds, with those names between backticks, and put what belongs together into a folder.

Of the others it has the short ones, and of long ones the names, the first lines and the headings: it can read them, and does so less reliably. With `"read_knowledge": "ask"` in `tools.json` it is given only names and first lines, and asks you before it reads one.

```markdown
# Test bench: signals and evaluation of the files that begin with TB_

## Signals

- `n_mot` is the speed of the engine, in 1/min. Below 600 it is not running.
- `p_oil` is the pressure of the oil, in bar.

## Before a value is told

- `p_oil` is filtered with a low pass of 5 Hz first. The raw maximum is wrong.
- The first 30 s after the start do not count.

## When a run is valid

`n_mot` has to stay at 1500 ± 50 between 60 s and 120 s. If it did not, the run is invalid and no values of it are told.
```

Write what is to be done, and also what is not: "high accelerations between kilometre 3.2 and 3.9 are no fault, the track is damaged there on purpose". Say how a place is found in the data: from which channel, from where to where.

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

A Python file in `tools/`. It runs in a process of its own, with the Python that is set in Options > Post Processing Settings, whenever the AI calls it:

```python
"""Looks up a part number in our list. Returns its name and its supplier."""

NAME = "part"

def run(number: str, year: int = 2026):
    return {"name": "...", "supplier": "..."}
```

The AI calls it `my_part`. The docstring says when to use it, and is all that the AI knows of it besides the names, the types and the defaults of what `run` takes. What it returns is given to the AI: a text, or anything that can be written as JSON. An exception is told as well, and what it prints is not. It can write files: it runs in the scratch folder of the chat. Files that begin with `_` are left out: import what several tools need from those.

Such a tool is code: "Ask before running code" is for it, too.
