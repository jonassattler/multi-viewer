@Claude DO NOT IMPLEMENT ignore the content

Under Options add another Entry "Controls" it should open a Menu which looks as follows:

Vertical Modifier [ Ctrl ] Horizontal Modifier [ Shift ] Transform Modifier [ Alt ]     # For each of these the User can choose one option, these options of course should not be doubled. I will write VM for Vertical Modifier HM for Horizontal Modifier and TM for Transform Modifier

----------------------------------------------------------------------
Left Mouse                                    | Drag View 
VM + Left Mouse                               | Drag View only in Vertical Direction
HM + Left Mouse                               | Drag View only in Horizontal Direction
Scrollwheel                                   | Zoom View only in Horizontal Direction   # Yes, this is inconsistent. But I want this specific behaviour.
VM + Scrollwheel                              | Zoom View only in Vertical Direction
HM + Scrollwheel                              | Zoom View
Right Mouse                                   | Select Zoom Region
VM+Right Mouse                                | Select Zoom Region only in Vertical Direction   # The new plotcore version should support this explicitly
HM+Right Mouse                                | Select Zoom Region only in Horizontal Direction
Double CLick Left Mouse                       | Reset Plot
VM + Double CLick Left Mouse                  | Reset Plot only in Vertical direction
HM + Double CLick Left Mouse                  | Reset Plot only in Horizontal direction
----------------------------------------------------------------------
TM + Left Mouse                               | Drag Plot, changing Shift and Offset               # When implementing this, the values plot should move exactly with the mouse and change the values of Shfit and Offset in that way
TM + Scrollwheel                              | Change Scale of Plot
VM + TM + Left Mouse                          | Drag Plot, changing only Offset
HM + TM + Left Mouse                          | Drag Plot, changing only Shift
----------------------------------------------------------------------

[ ] Reverse Scrolling     # When enabled the scroll direction is inverted for all Scrolling Operations
[ ] Scrollwheel also scrolls Vertical # This reverses the behaviour described above. When enabled scrolling by default scolls both directions. Only when HM is pressed is only the horizontal direction scrolled. Checking this box changes what is written in the table to match the actual behaviour.

- The new plotcore Version should have better support for custom keys.
- Implement the behaviour the settings describe
