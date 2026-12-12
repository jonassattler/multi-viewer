# Left Panel
The purpose of the Left Panel is to show which time series are available and for the User to select them.

## Wireframe

[Search Text field]
> Additional Options


> File1 {indicator}
  [ ] Time Series 1

> File2 {indicator}
  [ ] Time Series 1

[Remove All]

## Additional Information

The Search Text field should support wild cards and should search through time series. If less than 100 time series are found, the File Headers should be extended automatically, otherwise they should stay collapsed.
The matched region should be highlighted in the labels for the tiome series.

Additional Options is collapsable and should contain
    - A dropdown, where the User can filter by Units
    - A dropdown, where the User can select one of the opened file and only results from that file are shown
    - @Claude What else do you think should be included?

The deselect all button removes the checkmark from all time series.

The indicator should be a small icon which lets the user ditinguish what file type the data is from. They all should have different colors.
The File Name should be written so that the middle of the Filename gets the ... So that the begging and End are visible.

# Plot Pane

The Plot Pane is the most important part of the Application and the main focus of the user, so it must be high quality.

The Pane consists of Vertical Stack of Plots or Grouped Plots.

A Plot should look as follows.

```
  ┌────────────────────────────────────────────────────────────────────────────┐
  │                                                                            │
  │  Name of Time Series                                        [ REMOVE ]     │
  │  ┌─┬─────────────────────────────────────────────────────────────────┐     │
  │  │ │                                                                 │     │
  │  │ │                                                                 │   ┌─┤
  │  │ │                                                                 │   │ │
  │  │ │                        PLOT                                     │   │ │
  │  │ │                                                                 │   │ │
  │  │ │                                                                 │   └─┤
  │  │ │                                                                 │     │
  │  ├─┼──────────────────────────────────────────────────────────────── │     │
  │  └─┴─────────────────────────────────────────────────────────────────┘     │
  └────────────────────────────────────────────────────────────────────────────┘
```

On the Right there is a handle for dragging. With that the order of the plots can be changed or Plots can be dragged together to form a Plot group.

A Plot Group contains multiple Plots and either can be dragged as one or an individual plot can be dragged outside of it to ungroup that Plot.
A Plot Group has an Additional Dropdown a the very top, with 3 modes:
- Separate Y Axis. All Plots are drawn below one another.
- Same Y Axis All Plots are drawn in the same plot window with one single Y Axis
- Shared Y Axis. Plots are drawn into the same plot window but have their own Y Axis each. Plotcore supports this.

Regardless of Grouping all plots share the same X Axis. And scrolling the X Axis of one plot always scrolls the time axis of all plots.
At the bottom there is an indicator where in the total time range the currently zoomed in region is. That should line up *exactly* with the Time Axis of every Plot.

# Right Panel

On the Left Panel Files or Time Series can be selected by clicking on them. Information about them is then Shown On the Right Panel.
The right Panel contains 2 Headers if a Time series is selected.
The first Header is "Transform Data"
It contains a "Shift" value, which changes where on the Time Series the Plot appears, it shifts forwards and backwards in time.
It contains an "Offset" value which moves the Plot Up and down.
It contains a "Scale" value which muliplies the Data By that value.
Operations are Applied in that order. Shift, Offset and then Scale.

The second Header contains the information about the Time series.
