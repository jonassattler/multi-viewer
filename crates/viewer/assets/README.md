# Assets

Embedded in the binary with `include_bytes!` (see `src/carbon.rs`), the scripts with
`include_str!` (see `src/post/mod.rs`).

- `fonts/`: IBM Plex Sans (Regular, SemiBold, and the italics of both, which aliases are
  written in), IBM Plex Sans Condensed (Regular and its italics, for the charts of the KPIs) and
  IBM Plex Mono (Regular), from <https://github.com/IBM/plex> releases `@ibm/plex-sans@1.3.6`,
  `@ibm/plex-sans-condensed@2.3.1` and `@ibm/plex-mono@2.5.0`.
  SIL Open Font License 1.1, see `fonts/OFL.txt`.
- `icons/`: icons of IBM's Carbon Design System, the 32 px artboard of `@carbon/icons`
  11.93.0. Apache License 2.0, see `icons/LICENSE`. The `*--inner.svg` files are the
  `inner-path` of the filled icon of the same name on its own, so that the two can be tinted
  apart, as Carbon does (a yellow triangle with a dark `!`). `line--falling.svg`,
  `line--vertical.svg` and `line--horizontal.svg` are Carbon's `line--thin.svg` mirrored and
  turned: which way the lines of a watermark run. `pointer.svg` and `rotate-fit.svg` are the
  viewer's own, drawn to go with them.
- The colours of AI in `src/carbon.rs` are the `ai-*` and `chat-*` tokens of `@carbon/themes`
  11.87.0. Apache License 2.0 too.
- The colours of plotted series (`CATEGORICAL` in `src/carbon.rs`) are the 14 of the
  categorical palette of `@carbon/charts` 1.27.28. Apache License 2.0 too.
- The colours of paths on the map (`PATHS`) are of the same families, of which five were picked so
  that each is told from its neighbours without red or green, on white and on Gray 100.
- `syntax/`: what Python looks like to [syntect](https://github.com/trishume/syntect), which colours
  the scripts (`src/code.rs`): the syntax of [Sublime Text's
  Packages](https://github.com/sublimehq/Packages), with changes that are listed at its top. See
  `syntax/LICENSE`. Its colours are in `src/carbon.rs`, of the families that Carbon's own `syntax-*`
  tokens are of, and dark or light enough to be read on every ground that code is on.
- `scripts/`: the example scripts for post processing, and the README that says how one is
  written. "Add Example Scripts" writes them into the user's scripts folder.
- `llm/`: the README of the folder of the AI, which is written into that. What the AI is told is in
  `src/ai/prompt.md`.
