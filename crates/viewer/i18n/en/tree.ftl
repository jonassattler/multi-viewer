tree-options = Additional Options
tree-count = {$shown} of {$all} series
tree-remove-all-tables = Remove every table on the tab that is open, and its KPIs
tree-remove-all-page = Take every plot off the tab that is open
tree-remove-all-plots = Take every time series off the plot pane and the map
tree-remove-all = Remove All
tree-empty = No files open
    .hint = Open MDF, RPC III, Parquet, HDF5 or CSV files, or drop them onto the window.
tree-open-files = Open Files

tree-confirm-plot = Plot {$n} series?
    .text = Each gets a plot of its own. Reading them all may take a while.
    .text-groups = Reading them all may take a while.
    .go = Plot All {$n}
tree-confirm-add = Run the script {$n} times?
    .text = Once for each of those it is added to. That may take a while.
    .go = Add All {$n}
tree-search = Search: eng*temp, speed …
    .hint =
        Wildcards: * any text, ? any one character.
        Several words: a series must match all of them.
tree-search-channels = Search in Channels
    .hint = What is typed is looked for in the names of the channels and in their comments. Click again to look everywhere.
tree-search-files = Search in Files
    .hint = What is typed is looked for in the names of the files: all channels of a file that is found are listed. Click again to look everywhere.
tree-search-groups = Search in Groups
    .hint = What is typed is looked for in the groups of the files and in those they are in: all channels in one that is found are listed. Click again to look everywhere.
tree-search-units = Search in Units
    .hint = What is typed is looked for in the units of the channels. Click again to look everywhere.

tree-open = Open Files
tree-files = Files
tree-groups = Groups
tree-units = Units
tree-channels = Channels
tree-none = None
tree-list = List
tree-custom = Custom
tree-levels-hint = Click to switch it on or off, drag it to another place
tree-sort = Sort
    .hint = What the channels are sorted by, and the groups they are in
tree-ascending = Ascending
tree-descending = Descending
tree-tabs = Tabs
    .hint = A tab for each file, group, unit or channel name: only what is in the one you open is listed
tree-tabs-all = All
tree-tabs-several = Ctrl+click to open several
tree-tabs-more = {$n} more: search to find them
tree-color = Color
    .hint = What is the same by all that is on has the same color in the list
tree-label = Label
    .hint = What the row of a channel says, in this order. What the tree already says above it is left out
tree-dim-file = File
tree-dim-group = Group
tree-dim-channel = Channel
tree-dim-unit = Unit
tree-filter-only = Only { $count ->
            [one] 1 channel
           *[other] {$count} channels
        }
tree-filter-hidden = { $count ->
            [one] 1 channel
           *[other] {$count} channels
        } hidden
tree-filter-reset = Reset Filters
tree-filter-menu = Filter
tree-plot-menu = Plot
tree-expand = Expand
tree-collapse = Collapse
tree-expand-all = Expand All
tree-collapse-all = Collapse All
    .disabled = There are no groups in the list
tree-select-visible = Select All
    .hint = Select every channel that is listed now
tree-hide-selected = Hide
tree-exclusive = Show Only These
tree-plot-own = Each on Its Own
tree-plot-unit = Each Unit on One Axis
tree-plot-name = Each Name on One Axis
tree-plot-one = All on One Axis
tree-same-name = Same Name in Every File
tree-failed = failed
tree-no-unit = (no unit)
tree-no-group = (no group)
tree-quantity = Quantity
tree-any-quantity = All quantities
tree-match-case = Match Case
tree-search-aliases = Search Aliases Too
    .hint = A file or a series is found by the alias it was given and by its name; off, by its name alone. In the lists channels are picked from, too
tree-only-plotted = Only Plotted Series
tree-only-unclear = Only Series with Unclear Time
tree-hide-text = Hide series that cannot be plotted (text, bytes)
tree-hide-empty = Hide Empty Series
tree-show-groups = Show Groups
tree-reset = Reset Options
tree-nothing-found = No series match the search and options
tree-file-empty = No time series in this file
tree-opening = opening…
tree-found = {$found} datasets…
tree-reading = reading…
tree-unclear =
        {$unclear} series have a time that was guessed or is missing.
        Select one to check it or to set it.
tree-close = Close the file
tree-decoded =
        Decoded with {$files}.
        Click to load another DBC file.
tree-has-can = The file holds CAN frames: click to load a DBC file that decodes them.
tree-decoding = Decoding the CAN frames…
tree-remove-kpis-row = Remove its KPIs from the tables
tree-highlights-hide = Hide the highlights
tree-highlights-show = Show the highlights
tree-unplot = Remove from the plot
tree-plot = Plot
tree-kpis-elsewhere = KPIs are in the tables of the KPIs tab
tree-analysis-elsewhere = It is not over time: it is drawn in the Analysis tab
tree-cannot-plot = {$kind} values cannot be plotted
tree-being-made-with = Being made: {$doing}
tree-being-made = Being made
tree-waits = Waits for its turn
tree-show-file = Show File Details
    .hint = Select its file: what is known of it, its alias, and what closes it
tree-move-back = Move Back to Its Source
    .hint = List it under what it was made from again
tree-remove-kpis = Remove KPIs
    .hint = Take all that were made of it out of the tables
tree-set-alias = Set Alias…
    .hint = Another name for it, shown in italics before its own
tree-remove-alias = Remove Alias
tree-other-color =
    .hint = The next of the highlights' colors that no others have
tree-colors-by-script = The script sets the colors of these highlights. If there is a choice, it is among its settings
tree-attach = Attach to Time
    .hint = Show them on every plot over time, and on the timeline
tree-detach = Detach from Time
    .hint = Show them on the plots of their series alone
tree-add-to-map = Add to Map
    .hint = Draw it beside its path, in the colors of its values
tree-off-map = Remove from Map
    .hint = Its plot stays, if it has one
tree-alias-of-file = Alias of the File
tree-alias-of-series = Alias of the Series
tree-alias-none = None
tree-alias-go = Set Alias
tree-time-guess = The time is a guess
tree-tooltip-not-plottable = Not plottable; select it to see its details.
tree-tooltip-plot = Double-click or Enter to plot · drag into the plot pane
tree-not-opened = Could not open: {$error}
tree-dbc-attached =
        { $n ->
            [one] A DBC file is attached to it: select the file to apply it.
           *[other] DBC files are attached to it: select the file to apply them.
        }
tree-facts = {$type} · {$n} samples{$unit}

tree-suggest-series = Series
tree-suggest-alias = Alias
tree-suggest-group = Group
tree-suggest-file = File
tree-suggest-unit = Unit
tree-only-group = Group: { $it }
tree-only-group-hint = Only the time series in this group are listed
tree-only-file = File: { $it }
tree-only-file-hint = Only the time series of this file are listed
tree-only-take-off = List All Again
