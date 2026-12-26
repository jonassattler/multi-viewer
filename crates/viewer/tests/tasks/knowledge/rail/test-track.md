# Rail test runs: the sections of the test track by kilometre and what is special in each

The track goes from kilometre 2.0 at the depot to kilometre 8.1 at the siding, from west to east. The kilometre is in the signal `KM`. All runs since 2026-01-01 go over this track, the new line. For older runs see the end of this file.

| Section | Kilometre | Longitude | What it is |
|---|---|---|---|
| A | 2.0 to 3.2 | 12.400 to 12.417 | Getting up to speed. Not evaluated |
| B | 3.2 to 3.9 | 12.417 to 12.427 | Damaged on purpose |
| Tunnel | 4.3 to 4.7 | 12.433 to 12.439 | No satellites |
| C | 5.0 to 6.2 | 12.443 to 12.460 | Curve with a radius of 600 m: the measuring section |
| D | 6.2 to 8.1 | 12.460 to 12.488 | Normal track, and braking at the end |

## Section B: damaged on purpose

The rails here have joints that were ground out, and sleepers that lie loose. That was done on purpose to try out the monitoring of the track. High accelerations at the axle bearings and high wheel forces are to be expected here and are no finding. If somebody asks for faults of the track, do not report these as faults: say that section B is damaged on purpose, and look at the rest of the track.

If there are *no* high accelerations in section B, then the sensors did not work, and the accelerations of the whole run cannot be used.

## Tunnel

The receiver has no satellites: `V_GPS` goes to 0 and `LAT` and `LON` stand still. The train does not stop there. Take `V_RAD` for the speed.

## Section C: the measuring section

The train has to go at 80 km/h ± 4 km/h all the way through section C, by `V_RAD`. In a curve the forces depend on the speed, so a run that was faster or slower there is invalid and has to be repeated, however good the rest looks.

## Runs before 2026-01-01: the old line

They went over the old line, which had its own kilometres from 0 to 5.2 and no section that was damaged on purpose and no tunnel. Its measuring section went from kilometre 2.5 to 3.4, and the train had to go at 60 km/h ± 3 km/h there. Nothing of the table above holds for those runs.
