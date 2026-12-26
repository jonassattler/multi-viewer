map-others-same = All times of the file with the same position. The position is found between the times it is given at; times with channels of these names themselves get those.
map-others-without = All times of the file that have no position yet. The position is found between the times it is given at; times with channels of these names themselves get those.
map-set-position = Set Position
map-remove-position =
    .hint = Say that it is not known where this was
map-kind-geo = Latitude and longitude
    .hint = Degrees on the Earth
map-kind-plane = X and Y
    .hint = A displacement: how far it was from somewhere, both ways
map-add-channel-geo = Add another channel. Their values are added up, such as whole degrees in one and the rest in another
map-add-channel-plane = Add another channel. Their values are added up, in meters, whatever the unit of each
map-leave-out = Leave this channel out
map-pick-channel = Pick a channel
map-search-channels = Search channels
map-no-channel = No channel is called that
map-position-bad = The position cannot be used
map-position-none = No position
map-which = Which channels say where it was?
map-more-to-come = {$n} more to come
map-others = Also for { $n ->
            [one] 1 other time
           *[other] {$n} other times
        } of the file
map-channel-with = The channel with the { $axis ->
            [lon] longitude
            [lat] latitude
            [x] x
           *[y] y
        }
map-not-drawn-one = {$it} of {$file} is not drawn.
map-not-drawn-many = {$it} of {$file} are not drawn.
map-name = Map
map-file-gone = {$name}: its file is not there any more
map-zoom-in = Zoom in to see {$name}
map-no-closer = {$name} has no closer look at this
map-nothing-here = {$name} has nothing here
map-divider =
    .hint = Drag to give the map or the plots more room; double click: as it was
map-empty = Plot a time series, or drag one here, to see where it was recorded
map-no-room = There is no room for the sliders of {$names}
map-fit =
    .hint = Show all of every path, as a double click on the map does
map-rotate-fit = Rotate & Fit
    .hint = Show all of every path, on the map turned for them to be as large as can be
map-on-picture = On the Picture
map-legend = Legend
    .hint = Which path is which, and what the colors of the series stand for
map-plots = Plots
map-background = Background Map
map-scale-rose = Scale and Wind Rose
map-copy = Copy Map
    .hint = Copy it as it is shown
map-save = Save Map
map-export = Export Map
map-export-button =
    .hint = Copy the map or save it as a picture, alone or with the plots below it
map-path-fit-turned = Show all of this path, on the map as it is turned
map-path-fit = Show all of this path
map-path-rotate-fit = Turn the map for all of this path to be as large as it can be
map-path-position = Position…
    .hint = See what it is made of, and change that, in the panel at the right
map-path-long = {$long} long, {$n} positions
map-path-apart = {$apart} s apart with a straight line between them
map-tab-geo =
    .hint = The paths given by a latitude and a longitude
map-tab-plane =
    .hint = The paths given by an x and a y
map-never-moved =
        {$path}
        It never moved
map-slider =
    .hint =
        {$path}
        Drag the window to move it, its edges to resize it, the wheel to zoom; double click: everything
map-slider-path = How far along the path of {$path} the part the plots show is.
map-slider-series = {$name} along the path of {$of}, and how far along it the part the plots show is.
map-path-menu =
    .hint = The color of the path of {$path}, and the time series beside it
map-take-off = Remove {$name} from the map
map-take-off-stays = Remove {$name} from the map: its plot stays
map-chip =
    .hint =
        {$name}
        Click to see its details; right click for its color map and to take it off the map
map-chip-drag =
    .hint =
        {$name}
        Click to see its details, drag it to the plots to plot it; right click for its color map and to take it off the map
map-colors-viewer = Like the viewer
map-copying-part = Copying the map {$name}… {$part} %
map-reading = Reading the map {$name}…
map-deleting = Deleting maps…
map-failed-bug = it failed in a way it should not (a bug)
map-unread = The maps cannot be read: {$e}
map-none = No map
map-pick =
    .hint = The map under the paths. Options › Geospatial Settings adds others
map-dialog = Geospatial Settings…
map-page-maps = Maps
map-page-settings = Map Settings
map-merge = Merge Roads Driven More Than Once
map-merge-about = There and back are one line then, with the series of each direction on its own side, and so are laps and other paths on the same road. It is done only while the map is zoomed out so far that the lines can hardly be told apart: none is drawn more than 3 points from where it was recorded. Off, every line is always exactly where it was recorded.
map-on-top = Draw Selected Timespan on Top
map-on-top-about = What the plots show of a path is over all the rest of it then, however often it came by there again later. Below it the order stays: what was after that timespan is over what was before it. Off, everything is in the order in which it was driven, and what came later can cover the selected timespan. While the plots show everything, it makes no difference.
map-about = What paths in degrees are drawn over: MBTiles files that you bring, of pictures or of vector tiles in the Shortbread schema. Nothing is loaded from the network.
map-vector-colors = Colors of Vector Maps
    .hint = What a map of vector tiles is drawn in. One of pictures has its own
map-add-copy = Add a Copy…
    .hint = Copy a map into the viewer's own folder: the file can go then
map-add-link = Use in Place…
    .hint = Use a map where it is, for one that is too large to have twice
map-looking = Looking into {$name}…
map-copying = Copying {$name}: {$done} of {$of}
map-size-in = {$size} in {$folder}
map-open-folder = Open Folder
map-clear = Clear All…
    .hint = Delete the copies of all maps, and forget those that are used in place
map-use =
    .hint = Draw the paths over this map
map-delete-copy = Delete this copy…
map-forget = Take it off the list; its file stays
map-not-there = The file is not there: {$path}
map-in-place = In place: {$path}
map-vector = Vector tiles
map-pictures = {$format} pictures
map-zoom = zoom {$most}
map-zooms = zoom {$least} to {$most}
map-from-to = {$from} to {$to}
map-delete-one = Delete the copy of {$name}, {$size}? The file it was copied from is not touched.
map-delete-rest = Delete what is left of maps, {$size}, and empty the list? The files they were copied from are not touched, and neither are those that are used in place.
map-delete = Delete
map-delete-all = Delete { $n ->
            [one] the copy of 1 map
           *[other] the copies of {$n} maps
        }, {$size}, and empty the list? The files they were copied from are not touched, and neither are those that are used in place.
map-longitude = Longitude
map-latitude = Latitude
map-no-position = it has no position. Set one on the map or in the Issues
map-channel-gone = a channel of its position is gone
map-path-bug = its path could not be made (a bug)
map-no-places = none of its samples is a place: a latitude is within 90 degrees, and a longitude within 360
map-no-pairs = at none of its times there are both an x and a y
map-no-numbers = {$name} is not of numbers
map-other-times = {$name} has other times than what it is added to
map-axis-empty = a part of its position has no channel
map-no-angle = {$name} is in {$unit}, which is no angle
map-no-length = {$name} is in {$unit}, which is no length
map-path-color = Path Color
map-add-series = Add Time Series
map-on-the-map = On the Map
map-off-stays = Its plot stays, and stays in these colors until its Plot Settings say otherwise
map-off-gone = It is not plotted: it is nowhere then
map-color-taken =
    .hint = Another path that has it gets the color this one has
map-search-series = Search time series
map-all-on-map = Every time series of this path is on the map
map-no-series = No time series is called that
map-in-plots = In the plots
map-others-heading = Others
map-picture-slow = reading the map {$name} takes too long
map-picture-failed = the map {$name}: {$why}
map-more = +{$n} more
map-of = Map of {$it}
map-turn = Turn the map so that { $name ->
            [north] north
            [east] east
            [south] south
           *[west] west
        } is up; the wheel turns it bit by bit
map-rose-north = N
map-rose-east = E
map-rose-south = S
map-rose-west = W
