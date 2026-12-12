# Top panel
- Remove the name
- Add an Options Menu, which for now only contains the darkmode toggle and Plot Settings. Under Plot settings the User can select which plotting mode to use for the lines and whether antialiasing is enabled. And can select a color scheme for the plots.
- Have a single toggle at the top right which cycles between system, light and dark.
# Left panel
- Searching is broken. I searched for a term found in no file and then the panel expanded and the application crashed.
- If no time series is found in a file still show that file
# Central panel
- Remove the text about the controls
- Instead of putting individual Plots inside of Boxes, seperate them by a vertical lines, these vertical lines should be draggable to change the size of the plots. Only the size of the plot below and above should be changed By doing this try to make the layout tighter
- Groups should be indicated by a darker background and thicker lines on the top and bottom
- Seperate Y Axis means that each time series gets its own plot, as if the individual plots were just stacked on top of one another.
- There is still a lot of space between handle and plot which can be reduced.
- The time line at the bottom looks great, but save vertical space by removing the text in the middle and put the start and end times to the left and to the right. Try to put the time range intelligently on the bar as well.
- There is also a bug with the time line when it spans the time range to one side, resizing does not work correctly.
- Replace the Remov Button by the Same X used in the file view
- For a Grouped plot have the handles for the Plot and then next to that the dropdown for the Y axis. remove the ungroup and the plot count
- The Groups indicate the plots in them by having these Buttons. Make it so that these buttons without the X are used by the not grouped plots as well. That should also provide another way to grab and group them and makes it clear they are clickable. It also makes everything more consistent.
# General
- Drag and Drop does not work with Dolphin. Maybe that is a problem on my machine?
- From what I have seen you only tested with small files. You also need to make sure that the performance stays good if Time series have millionis of data points, and files have thousands of such time series.
