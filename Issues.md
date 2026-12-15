# Top panel
- I think the top panel can become a bit less tall and I do not like how the "Open" Buttons hover touches the separator to the left
- Override the design of the window Manager and take over the functions of the top bar yourself. Remove the Buttons for the mode toggle and add Buttons for Minimizing Maximizing and closing, as a Windowmanger would have. Make sure that their design is Carbon deisgn appropriate.
# Left panel
- The Scrollbar, when active reaches over the contents inside the panel.
- The X for removing things should be clearly colored red to indicate a removal action.
- When the Search results are long, they suddenly get cut off at the bottom
# Central panel
- The Drop Down for the Y Axis Method does not look good at all. The entries get cut off and they are not aligned at all. They should look more like the selected value.
- The X for removing things should be clearly colored red to indicate a removal action.
- The Menu for each Plot is cur off weirdly. The Name Staircase is Split over 2 Lines. Maybe see if there is a Carbon Line way to make the menu less wide.
- The Bottom Timeline needs to be redesigned. It should look as follows

    [|                 |               st:art [ |      ] st:op             |                  |]
start:time           st:ep                                                                 end:time

- For the fullly zoomed out view the steps should match the x steps of the plot exactly the interval of the currently visible time should be indicated on the timeline.
- The resolution should be appropriate to the zoom level
- Under Option have an Option for Time [] "Only Seconds", which displays the time as seconds. If turned off time, should be written in the hh:mm:ss.fraction of seconds format. dropping hours and minutes, if they are zero. In that mode the units should be dropped.
- Visually the design right now looks good, I like the colors
- It does not look like the Letters in the rounded squares used for the icons of the different File Types are properly aligned.
- Seperate the Gear Icon and the X Icon a bit more, to avoid accidental clicks. Also to the left of the close icon add a "minimize icon", that should make the plot disappear and only have the top bar there, clicking that icon again makes the plot appear again. Find an appropriate Carbon icon for that and make sure this feature looks good. This should work both for indiviudal Plots and Plot Groups.

# Right panel
- The Right Panel has entries for Time and Metadata. I do not like how they are collapsible Headers. Find a more Carbon appropriate way to handle this.

# General
- Use a much darker gray. I think the 100 neutral Gray from the IBM Colors would be a good fit also change the other colors in the dark theme accordingly. Make sure that the group Plots look good. I also want you to incease the contrast by doing this, so keep the text color of the dark theme. Also make the background of the light theme lighter.
- The widget which contains the handle, color and plot name does not look good. The Text is not centered within and the X does not work properly, it should be a bit more distinct and importantly right now hovering over it shows the mouse cursor for dragging and there is no indication that clicking will close it. The Cursor needs to change and the X needs to turn red. The X also only appears in group Plots. Instead of having the X in Group Plots there should be an icon for detatching that plot. Make sure it does not have the same issues as the X has right now.
- Many of the time series are broken. Markers and lines do not align, there are markers, but the lines do not lead to those. This is true for float32_lognormal.rsp with Random... Time seris and for the Pandand_wide speed_kmh time series. Investigate the root cause and fix it. If it is a plotcore bug write it in the issueforlater.md file with a detailed explaantion what is wrong.
- When dragging plot so, that the visual box is past the end of the time series they start looking awful, something goes wrong with the downsmapling. Investigate the cause and if plotcore needs to fix it, then indicate so in issuesforlater.md with a detailed report what needs to be fixed.
- The Zooming behaviour of the plots is wrong. They sometimes look totally different when zooming out. I think this si because of the way plot have different time scales on the x axis, although I vould be wrong about that. Again, if it is something plotcore needs to fix note it in the issuesforlater.md
- Take another look over the entire UI and make sure that, unless otherwise specified, it matches the Carbon design system.
