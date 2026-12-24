export-png =
    .hint = Pixels, without loss
export-jpg =
    .hint = Pixels, with some loss and nothing transparent
export-svg =
    .hint = Shapes, as sharp at any size: for the web and drawing programs
export-pdf =
    .hint = Shapes, as sharp at any size: for documents and print
export-too-many-pixels = {$w} × {$h} pixels are too many for a picture
export-no-clipboard = the clipboard cannot be used: {$e}
export-bug = drawing it failed (a bug)
export-nothing-to-copy = there is nothing to copy
export-nothing-to-show = there is nothing to show
export-nothing-plotted = There is nothing to see there: nothing is plotted
export-nothing-to-see = there is nothing to see
export-copying = Copying the { $noun ->
            [map] map
            [tab] tab
            [table] table
           *[plot] plot
        }…
export-saving = Saving the { $noun ->
            [map] map
            [tab] tab
            [table] table
           *[plot] plot
        }…
export-copied-size = {$named} copied, {$w} × {$h} pixels
export-not-copied = The { $noun ->
            [map] map
            [tab] tab
            [table] table
           *[plot] plot
        } was not copied: {$e}
export-not-saved = The { $noun ->
            [map] map
            [tab] tab
            [table] table
           *[plot] plot
        } was not saved: {$e}
export-tab = Tab
export-plot = Plot
export-saved-as = Saved as {$path}
export-saved-many = {$n} { $noun ->
            [map] maps
            [tab] tabs
            [table] tables
           *[plot] plots
        } saved in {$folder}
export-save-title = Save { $noun ->
            [map] Map
            [tab] Tab
            [table] Table
           *[plot] Plot
        }
export-export-all-title = Export All { $noun ->
            [map] Maps
            [tab] Tabs
            [table] Tables
           *[plot] Plots
        }
export-corner-auto = Where it hides the least
export-corner-top-right = Top right
export-corner-top-left = Top left
export-corner-bottom-right = Bottom right
export-corner-bottom-left = Bottom left
export-still-reading = its samples are still being read
export-nothing-to-draw = there is nothing in it to draw
export-no-figure = its figure could not be made
export-ratio-free = Free
export-copied = Copied to the clipboard, {$w} × {$h} pixels
export-it-not-copied = It was not copied: {$e}
export-it-not-saved = It was not saved: {$why}
export-title-table = Export Table
export-title-plot = Export Plot
export-title-map = Export Map
export-working = Working…
export-save-all = Save All
export-save = Save
export-copy = Copy to Clipboard
    .disabled = One picture can be copied, not a file for each { $noun ->
            [table] table
           *[plot] plot
        }
export-one = One picture
export-each = One file each
    .hint = A file for every { $noun ->
            [table] table
           *[plot] plot
        }, in a folder, numbered and with the { $noun ->
            [table] table
           *[plot] plot
        }'s name
export-one-page =
    .hint = All { $noun ->
            [table] tables
           *[plot] plots
        } where they are on the tab
export-one-all =
    .hint = All plots below one another, on one time axis
export-file-type = File Type
export-size = Size
export-title-is-table = Table Name as Title
export-title-is-plot = Plot Name as Title
export-title = Title
export-title-none = None
export-theme-map = Theme of the Map
export-theme-table = Theme of the Table
export-theme-plot = Theme of the Plot
export-watermark = Watermark
    .hint = The one that is set in Options › Watermarking, whether it is switched on there or not
export-more = More Options
export-transparent = Transparent Background
    .disabled = A JPG has no transparent parts
export-grid = Grid
export-axes = Axis Names
    .hint = The time, and the unit of the values
export-pins = Pinned Cursors
    .disabled = None is pinned. A right click on a plot pins one
    .disabled-map = There are no plots in it
export-highlights =
    .hint = What highlight scripts found
    .disabled = Nothing is highlighted in it
export-no-axes = A map of the Earth has no axes
export-line-width = Line Width
    .hint = As many times as wide as on the screen
export-map-height = Height of the Map
    .hint = How much of the picture's height the map has, over the plots
export-map-part = Part of the Map
export-map-window = As in the window
    .hint = What the window shows of it now, and more to the sides if there is room
export-map-all = All paths
    .hint = All of every path, as large as it can be
export-plots =
    .hint = Every plot that is not minimized, below the map
    .disabled = Nothing is plotted
export-tiles =
    .hint = The map that is under the paths, with whom it is of
    .disabled = There is no map under the paths. The list over the map picks one
export-scale =
    .hint = How long something on it is, and where north is
    .disabled = Its axes say that
export-legend-file = File in Legend
export-legend-series = Series in Legend
export-pixels = Pixels
export-millimeters = Millimeters
export-on-screen = As on the Screen
export-ratio =
    .hint = Width to height. Free, each is set on its own
export-text-size = Text Size
    .hint = Of the texts and the lines, which grow with the picture
export-resolution = Resolution
export-names = Names
export-cannot-draw = It cannot be drawn: {$why}
export-made-larger = Made larger than asked for, so that all of it is there
export-made-higher-map = Made higher than asked for, so that all of it can be read
export-made-higher = Made higher than asked for, so that its plots can be read
export-loading = Some samples are still being read
export-pixels-of = {$w} × {$h} pixels
export-as-shapes = drawn as shapes
export-title-tab-plots = Export Tab: { $n ->
            [one] 1 plot
           *[other] {$n} plots
        }
export-title-tab-tables = Export Tab: { $n ->
            [one] 1 table
           *[other] {$n} tables
        }
export-title-all = Export All: { $n ->
            [one] 1 plot
           *[other] {$n} plots
        }
export-one-column = One Column
export-two-columns = Two Columns
export-too-large = a picture of {$w} × {$h} pixels is too large
