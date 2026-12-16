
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
VM + Double CLick Left Mouse                  | Fit Points in View only in Vertical direction
HM + Double CLick Left Mouse                  | Fit Points in View only in Horizontal direction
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

# Status
2026-12-15: done, as Options › Controls (controls.rs has what the settings mean, pane.rs what they do to the plots).
- Picking a key that another modifier has swaps the two, so none is ever doubled. Both VM and HM held is both directions.
- TM can be X too, and only TM. In a text field an X is a letter and moves nothing.
- TM + Scrollwheel changes only the Scale, 1.1 times a notch; Shift and Offset stay.
- Reverse Scrolling is for the plots and the timeline. Lists, side panels and paging through the plots scroll as the system has it.
- In a group drawn in one figure, TM takes the line under the mouse, else the selected one if it is in that figure.
- Left as it is: above some 700 000 samples a plot's lines are made again on another thread, so it trails the mouse a little and ends where the mouse stops. Some window managers take Alt + drag for themselves; another TM, X for one, helps there.
