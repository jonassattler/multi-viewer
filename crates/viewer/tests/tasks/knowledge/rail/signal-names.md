# Rail test runs: names of the files and signals

For all files that begin with `RT_`: `RT_<date>_<vehicle>_<run>`, so `RT_2026-03-18_V2_R05` is run 5 of vehicle V2.

A signal is `<quantity>_<place>`, for accelerations with the axis behind it.

- Quantities: `a` acceleration, `Y` lateral force of a wheel, `Q` vertical force of a wheel, `YQ` derailment quotient Y/Q, `T` temperature, `p` pressure, `V` speed, `DMS` strain gauge on the bogie frame
- Places: `LA` axle bearing (Lager), `DR` bogie frame, `WK` car body, `BC` brake cylinder
- `11R` is bogie 1, wheelset 1, right wheel; `12L` is bogie 1, wheelset 2, left wheel. Left and right as seen in the direction of travel
- `V_RAD` is the speed from the wheel (Rad), `V_GPS` that of the satellite receiver
- `KM` is the kilometre of the track. We say where something is by that, not by the distance from the start

So `a_LA11R_z` is the vertical acceleration at the axle bearing of the right wheel of the first wheelset.
