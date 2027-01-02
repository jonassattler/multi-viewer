# multi-viewer

A viewer for the time series in measurement files. It opens MDF, RPC III, Parquet, HDF5
and CSV files side by side and plots their series over one time axis, whatever time each
of them was sampled at.

![Series from an MDF and an RPC III file, plotted below one another over one time axis, with the list of every open file beside them](docs/screenshot.png)

## Features

- **Files of several formats at once.** What a file is, is told from its first bytes, not
  from its name.

  | Format | What is read |
  |---|---|
  | MDF 3.x and 4.x (`.mf4`, `.mdf`, `.dat`) | See [crates/mdf/SPEC_COVERAGE.md](crates/mdf/SPEC_COVERAGE.md) for the parts of the standard that are covered |
  | RPC III (`.rsp`, `.tim`, `.drv`, `.rpc`) | Time histories |
  | Parquet (`.parquet`) | Numeric columns; the time is found or chosen |
  | HDF5 (`.h5`, `.hdf5`) | 1D datasets, with the time found in their group or one above; virtual datasets too, out of the files they are put together from. Compounds, complex numbers and texts are listed for [scripts](scripts/README.md#values-that-are-no-numbers) to make something of |
  | CSV and TSV (`.csv`, `.tsv`, `.txt`) | Columns of numbers, whatever is between them; the time is found or chosen |

- **CAN logs, decoded** with a DBC file, for one log or for all that are open.
- **Large files.** Series are read when they are looked at, and kept. Lists of hundreds of
  thousands of series can be searched, with wildcards, and grouped, sorted or coloured
  by file, group, unit or channel.
- **No spike is thinned away.** Plots are drawn by
  [plotcore](https://github.com/jonassattler/plotcore), which keeps every extreme at any zoom.
- **Time as the file says it, or as you do.** Where it is unclear, choose another series, a start and
  a step, or an index times a step: the number of the row, or a column that counts. So samples that
  were left out still take their time.
- **Files compared.** The list of channels is a plain one, or is grouped by file, by group, by unit,
  by name, or by several of these in an order of your own, so that what several files have in common is
  together. It is sorted and coloured by them, too.
- **Plots in groups:** below one another, on one y axis, or with a y axis each in one plot.
  Plots are ordered and grouped by dragging them. How a new group is drawn is set under *Options ▸
  Plot Settings*.
- **Units.** They are read as [UCUM](https://ucum.org) where possible and converted to the
  ones you choose, for each quantity or for a single series.
- **Shift, offset and scale** of a series, typed or by dragging its plot.
- **Post processing in Python.** A script in a folder of yours makes something of a series:
  another series, an analysis, KPIs or highlights, with settings the viewer shows. 27 [Standard
  Tools](scripts/README.md#the-standard-tools) for the usual things come with it, from limits and
  peaks to filters, spectra and statistics. See [how a script is written](scripts/README.md).
- **Analyses:** spectra, histograms, heat maps, one series over another, and whatever else a
  script makes that is not over time. They have a tab of their own, in which plots are put beside
  and below one another by dragging them.
- **KPIs:** numbers with names that a script makes of a series, of a group such as one run of
  several, or of a whole file. They are put side by side in tables, shown relative to one another,
  and drawn as bars or donuts.
- **Highlights:** points, lines and stretches that a script finds in a series, a group or a file,
  marked on the plots, the timeline and the map, in one color or in one for each kind.
- **An AI beside the data,** if you connect one: ask in the *AI Chat* where values are large,
  or have it plot, derive, mark and compare for you. It works with models on your own computer
  and with those of a provider. What it made is labelled as AI wherever it is shown. See [AI
  Chat](#ai-chat).
- **Aliases.** A file or a series can be given another name, which is shown in italics
  before its own. An HDF5 dataset with an attribute such as `Alias` comes with one. Legends say the
  names or the aliases, as *Options ▸ Plot Settings* has it.
- **Colour maps.** A plot can be drawn in the colours of its values, with a bar beside its axis
  that says which is which. There are maps of many colours, and from
  [Carbon](https://carbondesignsystem.com) maps of one and maps from one colour to another.
- **A map of where it was recorded,** over the plots, from a latitude and a longitude or an x
  and a y that the file has. What the plots show is highlighted on it, and time series can be
  drawn beside the path in the colours of their values.
- **Cursors** in one plot or all of them, which can be pinned.
- **In English and German,** as the system has it or as you pick, with a decimal point or a decimal
  comma. Scripts can have their names, settings and results in several languages. See
  [Language and formatting](#language-and-formatting).
- **Plots, maps and tables as pictures:** copied to the clipboard, or saved as PNG, JPG, SVG or
  PDF. Tables of KPIs are copied as text or saved as CSV, too.

Files are opened read-only. Nothing is sent anywhere, unless you connect an AI.

## Installing

Download a file from the [releases](https://github.com/jonassattler/multi-viewer/releases).
Both are for x86-64 and need nothing installed but a graphics driver with OpenGL.

**Linux:** the AppImage, for RHEL 8 (glibc 2.28) and anything newer.

```sh
chmod +x multi-viewer-<version>-x86_64.AppImage
./multi-viewer-<version>-x86_64.AppImage
```

Where there is no FUSE, start it with `APPIMAGE_EXTRACT_AND_RUN=1` set. Under Wayland it runs
natively, and is sharp on a screen that is scaled; `MULTI_VIEWER_BACKEND=x11` runs it through
XWayland, should anything be wrong with that. Its icon is in the task bar where the desktop lets a
window bring its own, as KDE Plasma does.

**Windows:** `multi-viewer-<version>.exe`, which runs as it is. It is not code-signed, so
SmartScreen warns the first time: *More info*, then *Run anyway*.

Post processing, and with it analyses and highlights, needs a Python with numpy, chosen under
*Options ▸ Post Processing Settings*. So does the AI, for scripts and calculations of its own.

## Using it

Open files with *Open…*, by dropping them onto the window, or on the command line:

```sh
multi-viewer drive.mf4 rig.rsp
```

*Recent* lists the files that were opened last. A right click on a file or a series in the
list on the left sets its alias, as does the field under its name on the right. Aliases are
not kept when the file is closed.

### The left panel

*Open Files* are at the top of the left panel, each with a × that closes it; a click on the heading
folds them away. Below them is the search, and below that the channels.

Files, groups, units and channels each have a colour and an icon of their own, wherever they are:
magenta, purple, green and blue. Groups are those a file has itself: the groups of an HDF5 file, the
channel groups of an MDF file, the buses and messages that a DBC decodes, the partitions of an
RPC III file. They are offered as long as a file that is open has some, and are in the order they have
in it unless the list is sorted by them.

**Search.** The buttons at its right say what is searched: files, groups, units or channels; with none
of them on it is all of these. `*` stands for anything, and in quotation marks, `"Vehicle Speed"` is
found as a whole. As you type, it suggests what it could be, and a tag says what each of these is. The
arrow keys go through them and Enter takes one, as a click does; Escape closes them, and once more
empties the search. A file that is suggested limits the list to that file, which a tag below the search
says, and its × undoes.

**The tabs** above the channels say how these are listed: as a *List*, or as a tree by *Files*, *Groups*,
*Units* or *Channels*. In *Custom* you put the tree together from blocks: a click switches one on or off,
and they are dragged into the order in which one is in the other, or moved there with the arrow keys. The
arrows between the blocks lead from one that is on to the next, and are faint where they lead nowhere.

**The row of a channel** says its name, its file, its group and its unit, in this order, as far as the tree
does not say it already: under a unit there is no unit, and with one file open no file. Of its group only
as much is there as tells it from others of its name: of `run_1 › engine` and `run_2 › engine` that is
`run_1 › …` and `run_2 › …`. *Label*, in the *Additional Options*, has other parts there, or in another
order.

| Above the tabs | |
|---|---|
| *Sort* | What the channels are sorted by, and which way round; *Custom* is by several, in an order of your own. With *None* they are in the order of the files |
| *Tabs* | Has all files, groups, units or channels as tags below it, and lists those that are picked; Ctrl picks several |
| The button beside them | Collapses all of a tree, and expands it again |
| *Additional Options* | What else is listed or left out: one quantity, only what is plotted, only what has an unclear time, nothing that is empty. *Color* has the channels in a colour for each file, group, unit or name, and *Label* says what is in their rows |

How the panel is at every start is set under *Options ▸ Channel Browser*, which says what each of these
does and has an example of how a channel is listed.

**Selecting and plotting.** A click on a channel selects it, Ctrl and Shift select several. A double
click or Enter plots what is selected, or takes it out if all of it is plotted; while the search is used
Enter is for that alone. What is dragged into the plots takes all that is selected with it. The dot before
a channel is in the colour it is drawn in, and grey while it is not. In a plot the line that is selected is
over the others and has an outline, which *Options ▸ Plot Settings* can do without; a click on a line
selects it in the list.

A right click on a group has *Expand*, *Collapse*, *Expand All* and *Select All*, which selects the
channels in it. *Plot* puts what is selected, or what is in the group, on the tab that is open: each on
its own, all on one axis, each unit on one axis, or each name on one axis. *Same Name in Every File* plots
what is called like that in every open file. From more than 100 series on you are asked first. A channel
can be hidden, or be the only one that is listed, and so can all of its file, group, unit or name; each
of these is a tag above the list, whose × undoes it.

### The plots

| Mouse | |
|---|---|
| Drag | Move the view |
| Wheel | Zoom in time |
| Right drag | Zoom to a region: a flat one is of a time, with all values, a narrow one of values |
| Double click | Reset the plot |
| Alt + drag | Move the plot itself: its shift and offset |
| Alt + wheel | Change the plot's scale |
| On a y axis, drag | Move that axis |
| On a y axis, right drag | Scale that axis: up magnifies, down shows more of it |
| On a y axis, wheel | Move that axis |
| On a y axis, Ctrl + wheel | Scale that axis around the pointer |
| On a y axis, Alt + drag | Take that axis, if the plot has more than one, and drop it on another y axis of the same plot |

Ctrl confines a drag or a zoom to the vertical, Shift to the horizontal. The wheel alone zooms
in time, or both ways if that is set there; with both keys held it always zooms both.
The keys can be changed, and are all listed, under *Options ▸ Controls*, where
a flat or a narrow region can be had as it is drawn, too. Brackets on the edges of such a region say
how far the pointer can go before it becomes a box, and a box has its corners marked.

Drag a plot onto another one to have both in a group. A series, a pill or a whole plot can also
be dropped on a y axis: the inner three fifths put the curves on that axis, the left or the
right fifth makes a new axis beside it. All y axes stay to the left of the plot. With Alt held,
a y axis itself can be dragged onto another of the same plot, with the same fifths. If every
curve ends on one axis, the group goes back to a common y axis. The picker in its header has a drawing of each way
the plots of a group can be arranged, over time as in the *Analysis* tab. *Options ▸ Plot Settings* says
for either tab how a new group is drawn: over time with a *Shared Y Axis* at first, which is one plot
with a y axis for each.

*Color Map*, in the settings of a plot, draws it in the colours of its values. They go from the
least to the most of the whole series, or between two values that are typed there. Below the maps is
all of the one that is used, where brackets pick a part of it; a double click has all of it again.
*Flip* turns a map round. Its colours are the same on a light theme and on a dark one. How wide lines
are, in one colour and in a colour map, is set under *Options ▸ Plot Settings*; pictures of plots
have them as wide.

A line goes straight from one sample to the next, but for integers and for whatever has no more than
256 different values, such as a gear or a switch: those are drawn as a staircase, which holds each
value until the next one. How many values that are is set under *Options ▸ Plot Settings*, and the
gear of a plot changes it for that one.

The cursor is on the sample nearest to the pointer, or with *Cursor Snaps to Time*, under
*Options ▸ Controls*, on the one nearest in time.

### The map

The *Geospatial* tab at the top puts a map over the plots. It asks which channels of a file say
where it was, and proposes those that look like it; a coordinate can be the sum of several
channels, such as whole degrees in one and the rest in another. One answer does for all series of
a file, whatever they were sampled at: between two positions they are on the line from one to the
other. It can be changed later, or taken away, under *Position* in the panel on the right. What
your files call a time, a latitude, a longitude, an x or a y can be added under *Options ▸
Advanced*, as regular expressions.

The slider beside the map is how far along the path the plots' window is. It and the timeline
move one another. Pointing at a plot marks the place on the map. Pointing at a path says when it
was there, on the timeline and in its plots, and how far along it that is; where it stood for a
while, from when to when. While the plots show a part of a path, a hollow disc is where that begins
and a filled one where it ends, each with an arrow the way it went. Of paths from several files or
channels each has a colour, which outlines its plots too. Each has a button over the map, whose menu
shows it alone and leads to its position.

A time series is put on the map by the button with the map at the right of its plot, by a right click
on it in the list on the left, or by dragging it there from either. It is drawn beside the path it was
recorded on, to the right of the way it went or to the left of it, in the colours of its values, and
its plot has a small map before its name. Where many of its samples are in one place it has the colour of the one that is
the farthest from its mean, so that nothing out of the ordinary is lost. Where a path crosses itself,
what was later is over what was before. The part that the plots show is over all the rest, for the
third of ten laps to be seen: *Draw Selected Timespan on Top*, in the *Map Settings* under *Options ▸
Geospatial Settings*, is on unless you switch it off. The rest is faint, and in its order below that.

A road that was taken there and back is one line with the series of either way on its own side, though
a receiver has the two some metres apart, and so is one that was taken by several laps or paths. That
is so only while the map shows the lines so close together that nobody could tell them apart: no line
is ever drawn more than 3 points from where it was recorded, and nearer by every one is right there.
Which roads are the same is found once, on the ground, so nothing goes anywhere as the map is zoomed.
The series of all of a map are on that side of their paths where there and back do not cover one
another. The *Map Settings* switch it off altogether.

What is highlighted is over everything else on the map: around a stretch of a path, or around its line
and the series beside it, on the side of the road that these are on. It is faint where the plots do not
show it. Each has its name on the map as long as any of it is in sight, stretches within others too:
the names are put where none is on another, farther out with a line to what they name if need be, and
where there is no room for all of them, where they cover the least.

A series has a slider of its own in these colours, and a red cross below that which takes it off the
map. The button below the slider of a path adds and removes such series, those that are plotted first,
sets their colour maps, and gives the path another colour.

The map is moved and zoomed with the same mouse buttons as a plot, always both ways at once, and
by spreading two fingers on a touchpad. Latitudes and longitudes are on a map as the web has it
(Web Mercator), with a scale in its corner and the coordinates under the pointer, or of the path it
is at. Shift and the wheel turn it, or the key that *Options ▸ Controls* has for that, and so does
the wheel alone over the wind rose; a letter of that is up once it is clicked. *Fit* shows all of the
paths, with nothing of them under the wind rose. *Rotate & Fit* turns the map as well, for the paths to
be as large as they can be, and out of the corner at the lower right, where the values are written.
Distances along a path are those on the globe. A position is forgotten when its file is closed, and
so are colour maps.

A position that is new less often than its file has samples, such as one of a receiver at 1 Hz in a
file at 100 Hz, repeats the last one until then. That is not a stop every second: what was recorded in
the meantime is put on the straight line from one position to the next, by its time. Where a position
repeats for much longer, it did stop if it goes on from about there; if the next one is far away, the
receiver had lost it, and the line goes there over all of that time. The hint of a path over the map
says how far apart in time its positions are.

*Export* over the map copies it or saves it as a picture, as it is shown or with a size, a title and
a theme of its own. Its menu has what is to be on that: the plots below the map, the map under the
paths, the scale and the wind rose, and a legend that says which path is which and what the colours of
the series stand for. *Export Map* can show all of every path, too, whatever the window shows of
them. Whom the map under the paths is of is said on every picture.

Under the paths there can be a map of yours: [where to get one](#getting-a-map) is said below.
*Options ▸ Geospatial Settings* adds one from an MBTiles file, and the list at the top right of the map
picks which one is shown. *Add a Copy* puts it into the viewer's own folder, *Use in Place* leaves a
large one where it is. *Clear All* deletes the copies, and never the files they came from. Nothing
of a map is loaded from the network, and who made one is named on it, as most of them ask for.

The tiles of a map are PNG, JPEG or WebP pictures, or vector tiles in the
[Shortbread](https://shortbread-tiles.org/) schema, as Geofabrik and VersaTiles have them. Vector
tiles are sharp however near they are, and light or dark: like the viewer, or as it is picked
under *Options ▸ Geospatial Settings*. The names of places, streets and water are written over them, and
the numbers of roads, but not over a path. A name is as it is written there, and in English or German
where the viewer has no letters for that.

### Analysis

Click a series in the list and a line opens under it with what scripts can make of it: a time series
or highlights in the *Time Series* and *Geospatial* tabs, an analysis as well in the *Analysis* tab.
Under a group or a file it has the same, for scripts that look at all that is in there or that calculate
with several series you choose. *Expression* does that with any of them, in
[Python](scripts/EXPRESSIONS.md).
Each opens the menu of its scripts. The [Standard Tools](scripts/README.md#the-standard-tools) are
there from the start: where there is no scripts folder, the viewer makes one with them in it. It never
touches one that is there, and *Add Standard Tools* in the same menu puts those into it that are
missing. What a script makes is listed below the series, in a colour and with an icon that say
what it is:

| | |
|---|---|
| Blue | A time series, plotted wherever the series can be |
| Magenta | An analysis, plotted in the *Analysis* tab |
| Purple | KPIs, in the tables of the *KPIs* tab |
| Teal | Highlights, drawn on what they were made from in colours of their own |

In the same colors is what a script made in the name of a series, wherever that is written: on a
plot, in a menu, in a legend or a picture. The hint of a plot's name says of which times it is.

Highlights get a colour each, as time series do, which is before their name in the list and on the
plots, the timeline and the map. There are twenty for them, each with a shade for the light theme and
one for the dark one, and no two are alike in either. They are given none that is hard to tell from
the line or the path they are on. A right click on them in the list has *Different Color* and *Choose
Color*.

A script can also [say itself](scripts/highlights/README.md#colors) which colour each of its highlights
has, to tell gears or kinds of events apart. All of them are in the dot before their name then, and only
the script and its settings change them.

Highlights of a group or a file are on every plot over time if all that is in there has one time in
common, and otherwise on the plots of what is in there. *Attach to Time* and *Detach from Time*, with a
right click on them, change that.

Drag what a script made to have it anywhere in the list: before or after another, or under another
series, a group or a file. That changes where it is listed, and not what it is made from. *Move Back
to Its Source*, with a right click, undoes it.

*Detailed Post Processing*, in these menus and with a right click on a series, has all scripts that take
the series, with their settings and an alias set before anything is made. Its search looks through
names, folders, descriptions and settings, finds what is written a little wrong too, and lists the
best first; the arrow keys go through what it found and Enter takes it. Under it are the kinds of
scripts: pick one or several to see only these. A click closes a folder and opens it again, as the
left and the right arrow key do. *Options ▸ Post Processing Settings* has the same list of all scripts,
with what there is to set of each. It is also where the scripts are read again, Python is started
again, and the time limit is set after which a script that does not end is stopped.

*Range* says what times an analysis or highlights are made of: the *Whole Series*; the *Time Window*, which are the
times the *Time Series* tab shows, and it is made again when those change; or a *Fixed Range*, which
stays as it is. A slider under it, and two fields, set the times. To move the slider of a *Time
Window* makes a *Fixed Range* of it.

- **Tabs.** *+* adds one, a double click on its name renames it, and dragging it moves it.
- **Dragging a plot,** by its header or out of the list, onto the edge of another puts it at that side.
  Onto the middle of one it joins it in a group, onto the edge of the whole tab it is beside
  all of them, and onto the name of another tab it moves there. What is between two plots can be
  dragged, too. A drop on a y axis uses the same fifths as over time, and with Alt held a y axis
  can be dragged onto another of the same plot.
- **Groups** have one list for how their plots are arranged, with a drawing of each way. An axis in the
  color of a plot is its own there, and a gray one is common to all.
  - *Stacked*, one below the other: with a common x axis, zoomed and moved together, or an own one each.
  - *Side by Side*, with a common y axis: two histograms compare by their heights, each over an x
    axis of its own, or both over a common one. What is in different units keeps a y axis each.
  - *In One Plot*: on common axes, or with an own x axis, an own y axis or both for each line. Plots
    over different things, such as a spectrum and a histogram, can so be in one. Heat maps cannot.
- ***Multi Cursor*** says the values of all plots at the place of the pointer, and those of heat maps over
  the same x and y at the same place in each.
- ***Linked Zoom*** moves the plots together whose x is the same.
- **The settings of a plot** make its axes logarithmic, or linear.
- ***Export*** at the right of the tabs copies or saves the whole tab as one picture.

### KPIs

In the *KPIs* tab, click a series, a group or a file and a line with *+ KPIs* opens under it, with the scripts that take that. With *Add to All* the same KPIs are made of every series
of that name in all open files, of all groups beside a group, or of all files. What has KPIs has its
name in purple in the list, with an × that removes them.

- **Tables.** Every result is a row, and every KPI a column. Results with the same KPIs, or with some
  of those of the others, are in one table; what a row has no value for is empty. Others have a table
  of their own. Where units do not convert into one another, they are beside the values instead of
  in the header. A row is dragged into another table by its label, or beside one, and tables are
  dragged by their bar and put on tabs as plots are.
- ***Hide Repeating*** leaves out of the labels what all rows have in common. An … stands where
  something is missing, and the header says what it is.
- ***Relative to This*,** with a right click on a value, a column or a row, divides everything by that:
  all values by the one, those of each row by the one in that column, or those of each column by the
  one in that row. What is divided by zero is NaN. *Options ▸ Table Settings* has them as percentages.
- **Sorting.** A click on the name of a column sorts by it: up, down, and as the rows were added.
- **Charts.** The list over a table draws it as bars or as donuts, *By Row*, with a color for each KPI,
  or *By KPI*, with a color for each row. What is in different units is not put together. A donut
  shows parts of a sum, and is not drawn where values are negative.
- **Export.** The menu over a table copies its values for a spreadsheet, as Ctrl+C does over it, saves
  them as CSV, or makes a picture of it.
- **Some of the time.** Like an analysis, KPIs can be of the times that the *Time Series* tab shows
  or of a fixed range: *Range*, among their settings, has both.

### AI Chat

*AI Chat*, at the right of the title bar, opens a column of its own at the edge of the window, and
closes it. The panel with the details of what is selected stays beside it. Where the window is too
narrow for both, that panel is collapsed until the chat is closed; the button on it opens it
all the same.

The first time the chat asks for a server: one with an **OpenAI-compatible** API, as local
programs such as llama.cpp, Ollama, vLLM or LM Studio have it, or with an **Anthropic** one. It
takes an address and, where one is needed, a key, which is kept in the keyring of the system, in
the settings, or only as the name of an environment variable. The connection can have a name of your
own, which is said wherever it is spoken of. *Connect* tries it, and says what is wrong if it does not
work. The list under what you write then has the models of that server.

Ask in your own words: "Where are large values in VehicleSpeed? Write the highest one beside each
stretch." It looks for the series, runs the script that marks them, with the settings for what you
asked, or writes one if none fits, opens the tab that shows it best, and answers
with times, values and, where a position is known, places. *Ask AI About This*, with a right click
on a file, a series, a plot or a KPI, points at that.

- **What it does is in the chat,** a line for each step, which opens to show what exactly was
  asked for and what came back. *Undo Changes* under an answer takes back what it changed in the
  viewer.
- **You decide what it may.** With *Ask before running code* and *Ask before changing the UI* it
  waits for you before it does either. Both are in the menu beside the model, which says what you
  chose while it is closed too. For opening and closing files and for writing to its knowledge base
  it always asks.
- **Scripts it writes** are drafts at first, and above the code is why none of those that are there
  would do. They are in no menu until *Save to Scripts* puts them into your scripts folder, right
  into the folder of their kind.
- **What an AI made has the AI label:** scripts, what they made, and what was derived from that,
  in the list, on plots, in tables and in pictures. A click on it says which model it was and
  when. Where nearly all of something is by an AI, it is lit in blue from below as well: the chat,
  the source of a script, the row of a table. The label is a line in the script. Once you have
  checked a script, *AI-Generated* under *Options ▸ Post Processing Settings* takes it out, and the light
  goes with it.
- **It goes by what you write down.** Its knowledge base is a folder of Markdown files, yours and
  those it writes when you tell it to remember something: what names and abbreviations mean, what is
  filtered before a value is read, the steps of your usual evaluation, which part of a track is damaged
  on purpose, when a run is not valid. Those that name an open file or its signals are given to it with
  your question, which the chat says below that, and it says in its answer which rules it went by. What
  you say in the chat goes before what is written there.
- **Its folder,** beside that of the scripts, has that knowledge base, which of its tools it may use,
  and tools of your own in Python. [What is in it, and how to write such
  files](crates/viewer/assets/llm/README.md) is said there as well.
- **Chats** are kept in that folder, to be read and gone on with, unless you switch that off. After
  its first answer the model finds a name for a chat, so that you find it again; the pencil beside it
  in the list gives it one of your own, which stays. If the model finds none, it is called by how it
  begins.

What you should know before you use it:

- What you write, and whatever of your files it needs for an answer, goes to the server you
  entered: names, metadata, values, pictures of plots. With a model on your own computer it stays
  there.
- Code that it runs has your rights. It is not in a sandbox. Read it before you allow it.
- It can be wrong. The numbers its tools return are those of the viewer, but what it says of them
  is its own.

### Watermark

*Options ▸ Watermarking* puts a watermark over the window: a *Text* across it, a *Repeated Text*, which
is all over it in the font size you set, or an *Image*. All have an opacity, and texts a color; lines
over the window can go with each. A picture that is exported has it too, unless you untick *Watermark*
there.

### Language and formatting

*Options ▸ Language & Formatting*, which has the icon with two scripts in every language, sets:

- **Language:** that of the system, English or German. A system in German, be it that of Germany,
  Austria or Switzerland, has the viewer in German, and any other has it in English.
- **Decimal Separator:** a point, whatever the language is, or a comma. It is for numbers that are
  shown, on axes and in pictures too. Both can always be typed.
- **Times:** as a clock has them, or in seconds only.
- **Tables as CSV and on the Clipboard:** `1234.5` with commas between the columns, or `1234,5` with
  semicolons, which is what a German Excel expects. Copied tables have tabs between them.

It is there at once, without a new start. What you named stays as it is, and so do the texts of
chats, which are in the language they were held in. Scripts are in the language they are written in,
unless they [say themselves in others](scripts/README.md#in-other-languages): the Standard Tools do so
in German. What a file's reader says is wrong with a file is
in English.

How a language is added is said in [crates/viewer/i18n/README.md](crates/viewer/i18n/README.md).

### Several windows, and when something goes wrong

The viewer can be open more than once. The windows share the settings, the maps, the scripts and the
chats: each keeps what was set in it, and of a setting that was changed in two of them the last one
counts. A chat that is gone on with in two windows is kept as two.

A file that is damaged is an error or a warning, and what can be read of it is there. One that another
program makes shorter while it is open can no longer be read, and says so. Should something fail inside
the viewer itself, it says that and goes on, and writes what it was to `crash.log` in its cache folder:
`~/.cache/multi-viewer` on Linux, `%LOCALAPPDATA%\multi-viewer\cache` on Windows and
`~/Library/Caches/multi-viewer` on macOS. That file stays on your computer.

### Getting a map

The viewer comes without a map and downloads none. These are free, and once one of them is on your
disk no network is needed:

**A country or a part of one,** as vector tiles, from
[Geofabrik](https://download.geofabrik.de). Go to the region there and download the *vector tiles
package conforming to Shortbread schema* under *Other Formats and Auxiliary Files*, a file such as
`bremen-shortbread-1.0.mbtiles`. Large countries, such as Germany or France, have only maps of their
parts. Bremen is 27 MB, Switzerland 580 MB and Australia 2.8 GB.

**Any rectangle of the Earth,** from [VersaTiles](https://download.versatiles.org). *Download* on
that page puts a command together for a bounding box and the format `.mbtiles`, which
[their program](https://docs.versatiles.org/guides/install_versatiles) runs. It gets only the tiles
in that box, which is west, south, east and north in degrees:

```sh
versatiles convert --bbox "8.4,53.0,9.0,53.7" \
  https://download.versatiles.org/osm-vector/osm-vector.versatiles bremen.mbtiles
```

`satellite-raster` in place of both `osm-vector` is a map of satellite pictures, which they call
an alpha version.

**Your own,** from [QGIS](https://qgis.org): *Generate XYZ tiles (MBTiles)* in its processing
toolbox writes what a project shows as pictures. Whether you may do that with a map that is not
yours is for its owner to say; OpenStreetMap's own servers do not allow it.

Then *Add a Copy…* under *Options ▸ Geospatial Settings* takes the file. Others are refused with the
reason: `.pmtiles`, `.versatiles` and `.osm.pbf` files are no MBTiles, and vector tiles in other
schemas, such as OpenMapTiles or Protomaps, cannot be drawn.

The first two are made of [OpenStreetMap](https://www.openstreetmap.org/copyright)'s data, which is
free to use if its contributors are named: that is what the line at the upper left of the map is for,
on the screen and on pictures. The satellite pictures are of others, and a map that does not say whose
it is has no such line.

## Building

Rust 1.95 or newer and a C++20 compiler, for plotcore.

```sh
cargo run --release -p multi-viewer -- file.mf4
cargo test --workspace
```

`packaging/build-local.sh` builds the files of a release on Linux, the Windows one too; what
that needs is said in `packaging/windows/build-cross.sh`. The test data is described in
[testdata/README.md](testdata/README.md).

| Crate | What it is |
|---|---|
| `mdf` | Reader for ASAM MDF 3.x and 4.x |
| `rpc3` | Reader and writer for MTS RPC III |
| `dbc` | DBC parser, and CAN and CAN FD frame decoder |
| `basemap` | The map of the Earth that paths are drawn on, and the library of maps under them |
| `mapped` | Files mapped into memory that another program may shorten |
| `tsmodel` | The model every format is read into: series, shared time bases, units |
| `tsio` | Opens files of every format as that model |
| `llm` | Talks to language models over the OpenAI and the Anthropic API, and has them call tools |
| `viewer` | The application |

## License

BSD 3-Clause, see [LICENSE](LICENSE). What the executables contain of others is listed with
its licences in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt). The application shows
both under *Options ▸ About*, and `multi-viewer --licenses` prints them.
