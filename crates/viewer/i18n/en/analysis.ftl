analysis-stacked = Stacked, Common X
    .hint = One X scale, zoomed and moved together
analysis-stacked-own-x = Stacked, Own X
    .hint = Each has its own X scale, zoomed by itself
analysis-beside = Side by Side, Own X
    .hint = Heights compare directly, each has its own X scale
analysis-beside-common-x = Side by Side, Common X
    .hint = The same scales in all, zoomed and moved together
analysis-together = One Plot, Common Axes
    .hint = All lines share the same scales
analysis-together-own-y = One Plot, Own Y
    .hint = Each line has its own Y scale
analysis-together-own-x = One Plot, Own X
    .hint = Each line has its own X scale
analysis-together-own-xy = One Plot, Own X and Y
    .hint = Each line fills the whole plot
analysis-axes-common-x = Common X Axis
analysis-axes-own-x = Own X Axes
analysis-axes-common-y-own-x = Common Y Axis, Own X Axes
analysis-axes-common = Common X and Y Axes
analysis-axes-common-x-own-y = Common X Axis, Own Y Axes
analysis-axes-own = Own X and Y Axes
analysis-lines-only = Only for lines: heat maps would hide one another
analysis-same-unit-only = Only values in the same unit have a common Y axis
analysis-numbers-x = The same numbers along X, though they are in different units
analysis-numbers-y = The same numbers along Y, though they are in different units
analysis-arrange =
    .hint =
        How the plots of this group are arranged.
        {$part}: {$name}. {$what}
analysis-part-stacked = Stacked, One Below the Other
analysis-part-beside = Side by Side
analysis-part-together = In One Plot
analysis-own-axes = An axis in the color of a plot is its own, a gray one is common to all
analysis-all-plots = Beside all plots
analysis-plot-here = Plot it here
analysis-all-tables = Beside all tables
analysis-into-table = Into this table
analysis-put-here = Put it here
analysis-split = Split
analysis-divider =
    .hint = Drag to give the { $holds ->
            [plots] plots
           *[tables] tables
        } on one side more room
analysis-refused-same = It is there already
analysis-refused-there = That tab has it already
analysis-refused-deep = They can only be split four times in one another
analysis-refused-kpis = They have different KPIs
analysis-refused-many = A tab has room for {$most} { $holds ->
            [plots] plots
           *[tables] tables
        }
analysis-refused-small = There is no room for another { $holds ->
            [plots] plot
           *[tables] table
        } there
analysis-empty = Hover over a time series on the left and add a Derived Analysis, tick one that is there, or drag it here
analysis-tabs-right = More tabs to the right
analysis-tabs-left = More tabs to the left
analysis-tab-new = New tab
analysis-tab-rename = Rename
analysis-tab-close = Close Tab
    .hint = Close the tab and remove its { $holds ->
            [plots] plots
           *[tables] tables
        }
analysis-tab-name = Name
analysis-copy-tab =
    .hint = Copy all plots of this tab as one picture
analysis-export-tab =
    .hint = Set its size, title, legend and theme first
analysis-export =
    .hint = Copy or save the plots of this tab as one picture
analysis-multi =
    .hint = A cursor in every plot over the same x as the one under the pointer
analysis-linked = Linked Zoom
    .hint = Plots over the same x are zoomed and moved together
analysis-equalize =
    .hint = Equalize: give the plots beside one another the same room
analysis-fit =
    .hint = Fit: show everything in every plot, as a double click does
analysis-tab-plots =
        { $n ->
            [one] 1 plot
           *[other] {$n} plots
        }
analysis-tab-tables =
        { $n ->
            [one] 1 table
           *[other] {$n} tables
        }
analysis-tab-empty = Nothing on it yet
analysis-tab =
    .hint = {$has}. Double click to rename it, drag to move it, and drop { $holds ->
            [plots] plots
           *[tables] tables
        } on it
