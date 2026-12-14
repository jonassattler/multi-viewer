@Claude DO NOT IMPLEMENT ignore the content

# Units and Quantities
- Under Options there should be "Units Menu", which creates a Popover Menu, where the User can select what Units for which Quantities he wants.
- It should look as follows:

Quantity      | Auto Convert | Units
-------------------------------------------
Displacement  | []           | [m]   
Speed         | []           | [m] / [s]  
Acceleration  | []           | () [m] / [s]² () g    # The User selects either which base Units to user, or whether acceleration should be specified as multiples of g.
Force         | []           | [N]
Torque        | []           | [N] • [m]
Frequency     | []           | 1 / [s]


[m] [s] and [N] all contains Dropdown Menus, which are active if the Auto Convert Option is enabled.
[m] has the following options m, mm, km
[s] has the following options s, h h is for hours
[N] has the following options N, kN

- On the right Panel There is the Transform Data Menu. Below Scale there should be a menu which looks like this
[] Convert to <  >
- In the < > there is a menu which depends on the quantity of the data. E.g. if it is speed it is the same menu as in the popover [m] / [s]. But even if it is not one of the quantities in that menu there still should be a dialog where the user can selected the Units.
- The < > Menu is only active when the [] is active. The checkbox is off by default, except when the quantity matches a quantity which is also found in the Quantity Menu, then it is by default active and set to the values the user has selected there.
- Unit Transformations are performed after scale offset and Shift.
- The changes in Units of course should be reflecte in the plot, which is trsnaformed and shown with the selected units.
- Clicking reset disables the Auto Unit conversion.
- For acceleration the dialog in the right panel should be the same as in the popover.
- On the left Panel under Additional Options add another drop down filter, where the user can select which physical quantity the dataset should have. The first 6 entries should be the one in the popover menu, then below that list between them a seperator have a "Other" Option and a "Unknown" Option. After Another seprator come other physical quantities by alphabetic order. Come up with a reasonable list of quantities based on common Unit combinations.
- Under Information if the time series contains no units, the User can assign unts themselves. Maybe it is best to first select a Quantity and then the User can select the Units for that quantity with similar menus as before. The menu for selecting a quantity should be similar to that for Searching.
