@Claude DO NOT IMPLEMENT THESE

- With the staircases the Curor jumps to points where there is no real datapoint. Plotcore needs a native staircases plot type, which works properly. So the work needs to be done in plotcore and then implemented here.
    - This is needed to fix a zooming bug with staircases.
    - Claude says: "plotcore bug: the pinned plotcore version draws some lines wrongly when zoomed in. It affects lines with their own (non-evenly spaced) time that have roughly 700–1,400 points on a typical pane. Every other sample was drawn at its neighbour's x, which turned staircases into diagonals and put marks beside the line. This also affected ordinary plots before my changes. I worked around it by padding such lines with empty points up to 16,385, which costs about 260 KB per line. A regression test covers it. The real fix belongs in plotcore (foldCloser in Plot.cpp), and once that is fixed, held_len in pane.rs can be removed."
