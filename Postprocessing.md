@Claude DO NOT IMPLEMENT ignore the content

The Application should support on the fly post procssing by python Scripts. This should work as follows.
- There is a user directory, with some good default directory both for Linux and Windows. Inside that directory are python files, which get a time series and metadata about the time series and from that produce another time series. The Script can also declare different Units for the new time series and also a differnt time base. It also declares a Name and can also declare settings. My program metasim-gui already has a similar feature, which you should look at.
- The User selects a python interpreter or maybe also a python environement in the Options Menu, that interpreter/venv will be used to execute the python Scripts.
- In the UI every time series gets an icon for postprocessing, there the User can select which post processing script they want to execute. Find a good Carbon icon for that. I think the function Math symbol looks appropriate.
- Post processing should be associated with the Teal color from the IBM Colors, choose one Teal value for the Light and one for the Dark Theme.
- Post processed Datasets appear under the Dataset and are indenteted and their Text should have a different color.
- The color of  line Plots of post processed data should not be handled specially and need not be associated with Teal at all
- Each post processing dataset also gets a Menu which is accessed by an appropriate Carbon Icon next to it, if the postprocessing script declares any options. Clicking that icons opens a script specific options menu.

