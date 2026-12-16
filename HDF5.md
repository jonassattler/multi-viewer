Implement support for the HDF5 Data Format.

- The Tree View should appear in the left panel, where groups are collapsible, similar to what exists now for the different File Formats.
- Only 1D Datasets are considered valid for plotting
- The time series should be identified by first searching in the group of the dataset for a 1D array calle "Time", ignoring capitalization and checking whether the size is compatible. This can be done for every valid 1D dataset. Next Search the level above, etc.
- Search in the attributes of each dataset for a Unit value, capitalization irrelevant. From that you should try to deduce the units.
- By this, just like the other formats, you should map HDF5 Files to the internal file format
- Use hdf5-pure as a rust crate
- Datasets should be loaded lazily and kept in cache, do not load the entire file at once and do not drop results immediately. Performance is important. Clearly indicate loading operations.
- The Viewer should be able to support HDF5 Files with Hundreds of groups, which have thousands of datasets each. So this needs to be implemented intelligently and the left Panel should not by default open groups with many datasets or groups in them.
