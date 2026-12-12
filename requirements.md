# Purpose
This tool should be used to view time series data stored in different file formats.
The user should have the ability to browse through all available time series, select which ones to plot and then interact with those plots.

# Step 1

## File formats
For now the supported file formats should be.
.mdf both 3.x and 4.x
.rpc3 the file format used for durability analysis
.parquet a common more general format

All of these file formats should be supported and applicable for reading.
What these formats have in common is that every one defines a list of time series, each time series can have its own time point or a file may share a common time series.
This needs to be extracted from each file and the viewer needs to visualize these time series, even when different time series, with differnt time points are plotted together.
Maybe it is ambigous what the time points are, in that case the User needs to decide what the correct time points are. Either by selecting a series, which contains the values, or by assigning an evenly spaced time range.

A very important step is that each of these different file formats needs to be parsed into an *internal* file format, which is agnostic to which file format the time series is from.
The data each time series in the internal format must contain is at least:
- Time steps, this might be shared across a file and repeatedly storing the same information must be avoided
- Value at each time ste, this could have many different datatypes, .mdf also reads in CAN for example.
- Name, what the time series is called
- Unit, Optional, but should be converted to UCUM Units the best way possible
- Origin, which File the data is from
- Metadata, maybe it is useful to be able to store arbitrary metadata as a dictionary
- Anything else you might think is a good idea

These files can potentially be very large, so this software should support lazy loading of files. Meaning that files should remain on disk and are only accessed when the User needs them. If files are small they should be read in full though. Once data is read from a dataset it should remain cached.

Crates need to be built for reading .rpc3 and .mdf files. Test those EXTENSIVELY and implement the specification as fully as possible, use test files to make sure it works correctly.
Parquet files should have standard crates available so nothing needs to be built for that.

# Step 2

## Basic UI

For now build a basic UI in egui.
It should contain a panel on the left, where all files are listed and for each file all time series are liste. Clicking on a time series opens it in the plot in the middle pane and the right panel contains info about the selected time seris.

For plotting always use the plotcore library developed under https://github.com/jonassattler/plotcore

