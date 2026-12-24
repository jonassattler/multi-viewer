kpi-all-zero = all are zero
kpi-negative = negative values
kpi-not-drawn = Not drawn
kpi-path = Path
kpi-relative = Relative to This
kpi-absolute = Clear Relative
    .hint = Show the values as they are again
kpi-hide = Hide Repeating
    .hint = Leave out of the labels what all rows have in common: it is said over them instead
kpi-relative-to = Values relative to
kpi-as-text = Copy as Text
    .hint = Copy its values for a spreadsheet, all digits of them
kpi-as-csv = Save as CSV
    .hint = Write its values into a file, with whole paths and units
kpi-empty = Hover over a time series, a group or a file on the left and add KPIs
kpi-remove-table = Remove the table and its KPIs
kpi-by =
    .hint = What is together. {$by}
kpi-shown =
    .hint = What the KPIs are drawn as
kpi-export = Export
    .hint = Export the table: copy it, or save it as text or as a picture
kpi-with-keys = {$what}. {$keys} does too, over it
kpi-copy-picture = Copy Picture
    .hint = Copy it as a picture, as it is shown
kpi-save-picture = Save Picture
kpi-export-picture = Export Picture…
    .hint = Set its size, title and theme first
kpi-making = The KPIs are being made…
kpi-no-values = There are no values to draw
kpi-settings = Settings
kpi-remove = Remove
kpi-tip-row = Row
kpi-tip-kpi = KPI
kpi-tip-value = Value
kpi-tip-share = Share
kpi-empty-value = empty
kpi-relative-value =
    .hint = Divide every value of the table by this one
kpi-relative-column =
    .hint = Divide the values of each row by the one it has in this column
kpi-relative-row =
    .hint = Divide the values of each column by the one in this row
kpi-copy-tab = Copy Tab
    .hint = Copy all tables of this tab as one picture
kpi-save-tab = Save Tab
    .hint = Save them as one picture: PNG, JPG, SVG or PDF
kpi-export-tab = Export Tab…
    .hint = Copy or save the tables of this tab
kpi-as-text-all =
    .hint = Copy the values of all tables for a spreadsheet, one below the other
kpi-equalize =
    .hint = Equalize: give the tables beside one another the same room
kpi-copied =
        { $tables ->
            [one] Table
           *[other] {$tables} tables
        } copied as text, { $rows ->
            [one] 1 row
           *[other] {$rows} rows
        }
kpi-units-differ = Its values are in different units, each beside its own
kpi-column =
    .hint = Click to sort by it, right click to have every row relative to it
kpi-row =
    .hint = Right click to have every row relative to it
kpi-corner =
    .hint =
        Where the KPIs are from
        Click to sort by it
kpi-corner-common =
    .hint =
        What all rows have in common: {$it}
        Click to sort the rows by the rest
kpi-label =
    .hint = Click to see how it was made, right click for its settings. Drag it to another table, or beside one to have a table of its own
kpi-value-of = {$kpi} of {$it}
kpi-unit-column = {$name} (Unit)
kpi-percent = Relative Values as Percent
    .hint = What all values of a table are relative to is 100%. Off, it is 1. Values that are divided by one in another unit are never percentages
kpi-as-table = Table
kpi-as-bars = Bar Chart
kpi-as-donuts = Donut Chart
kpi-by-row = By Row
    .hint = The KPIs of a row together, each KPI in a color of its own
kpi-by-kpi = By KPI
    .hint = A KPI of all rows together, in the colors of their time series
