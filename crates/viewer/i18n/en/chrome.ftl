chrome-open = Open…
    .hint = Open MDF, RPC III, Parquet, HDF5 or CSV files (Ctrl+O)
chrome-window-restore = Restore
chrome-window-maximize = Maximize
chrome-window-minimize = Minimize
chrome-recent = Recent
chrome-recent-none = No files were opened yet
chrome-recent-clear = Clear List
    .hint = Forget these files here; they stay where they are
chrome-options = Options
chrome-theme = Theme
chrome-align = Align Files by Recording Start
    .hint = Place each file's series at its recording's start time relative to the earliest file, rather than every file from 0
    .disabled = Needs two or more files that know when they were recorded
chrome-plot-settings = Plot Settings
    .hint = How plots are drawn, what their legends say, and the colors they have
chrome-controls = Controls
    .hint = What the mouse does on a plot, and the keys held with it
chrome-table-settings = Table Settings
    .hint = What the tables of KPIs show their values as
chrome-units = Units Menu
    .hint = Quantities that convert of their own accord, and their units
chrome-maps = Maps
    .hint = The maps that can be under a path: add them, and take them away
chrome-post = Post Processing
    .hint = The Python that runs your post processing scripts, and where they are
chrome-advanced = Advanced
    .hint = What channels are called in your files that are a time or a position
chrome-watermark = Watermarking
    .hint = A text or an image over the whole application, and lines under it
chrome-watermark-show = Show Watermark
chrome-load-dbc = Load DBC for All Files…
    .hint = Decode the CAN frames of every open file that holds them ({$can}) with a DBC file. The DBC button beside a file in the list loads one for that file alone.
    .disabled = No open file holds CAN frames
chrome-about = About
    .hint = The version, and the licenses of multi-viewer and of what it is made of
chrome-status-found = {" "}{ $n ->
            [one] 1 dataset
           *[other] {$n} datasets
        } so far
chrome-status-reading = Reading {$files}…{$found}
chrome-status-reading-one = Reading a time series…
chrome-status-reading-many = Reading {$reading} time series…
chrome-status-reading-any = Reading…
chrome-status-stop = Stop
    .hint = Stop the post processing script that runs
chrome-status-dismiss = Dismiss
chrome-status =
    .hint = Samples read stay in memory until their file is closed
chrome-badge-not-open = not open yet
chrome-badge-other = other
chrome-status-counts =
        { $files ->
            [one] 1 file
           *[other] {$files} files
        } · {$shown} · {$cached} cached
chrome-status-plotted = {$n} plotted
chrome-status-kpis =
        { $n ->
            [one] 1 KPI result
           *[other] {$n} KPI results
        }
chrome-rail-info = Info: the details of what is selected
chrome-rail-chat = AI Chat: ask about the data, and have the viewer worked
chrome-rail-close = Close this panel
chrome-rail-waits =
        {$hint}
        It waits for you
chrome-rail-works =
        {$hint}
        It is at work
chrome-tab-time-series = Time Series
    .hint = The plots
chrome-tab-map = Geospatial
    .hint = The plots, and a map of where they were recorded
chrome-tab-analysis = Analysis
    .hint = Spectra, histograms and whatever else scripts make of the series
chrome-tab-kpis = KPIs
    .hint = Tables and charts of the key figures that scripts make
chrome-about-title = About multi-viewer
chrome-about-copyright = Copyright © 2026, Jonas Sattler. Under the BSD 3-Clause License.
chrome-about-licenses = Licenses of multi-viewer and of what it is made of
chrome-about-version = Version {$version}
chrome-notice-open = {$file} is open already
chrome-notice-warnings = {$name}: opened with { $warnings ->
            [one] 1 warning
           *[other] {$warnings} warnings
        }
chrome-notice-unread = {$name}: {$n} series could not be read
chrome-notice-decoded = {$name}: {$signals} signals of {$messages} messages decoded from {$frames} frames
chrome-notice-watermark = The watermark cannot be read from {$path}: {$why}
chrome-notice-not-open = the file is not open
chrome-notice-dbc-everywhere = {$name}: every file with CAN frames has it already
chrome-pick-open = Open measurement files
chrome-pick-dbc = Load DBC
chrome-pick-dbc-all = Load DBC for all files
chrome-pick-python = Python interpreter
chrome-pick-environment = Folder of a Python environment
chrome-pick-scripts = Folder of the post processing scripts
chrome-pick-watermark = Image of the watermark
chrome-pick-map-copy = Map to copy
chrome-pick-map-use = Map to use where it is
chrome-file-bug = the reader failed on it (a bug)
chrome-filter-all = All files
chrome-filter-data = Measurement files
chrome-filter-images = Images
chrome-filter-maps = Maps (MBTiles)
chrome-filter-programs = Programs
