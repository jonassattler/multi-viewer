# Rail test runs: how a run is evaluated, step by step, and which limits hold

This is how we evaluate every run of the `RT_` files. If somebody asks for "the usual evaluation", it is these steps in this order. The rules for single quantities hold as well when only that quantity is asked for.

## 1. Is the run valid?

Look up in `test-track.md` which speed section C needs. If the train did not keep it, the run is invalid: say so, with the speed it had, and stop there. Values from an invalid run are not given as results.

## 2. Prepare the signals

- **Wheel forces (`Y`, `Q`) and the derailment quotient (`YQ`)** are low-pass filtered at 20 Hz before anything is read from them. The telemetry adds short spikes at more than 40 Hz that are no forces. A maximum of the raw signal is wrong.
- **Strain (`DMS`)** has an offset that is another one in each run. Subtract the mean of the first 15 s, when the train stands still, before you tell a value.
- **Accelerations at the axle bearings (`a_LA…`)** are not filtered: the short peaks are what we look for.
- **Temperatures and pressures** are taken as they are.

## 3. Read the values

- Highest wheel forces, highest derailment quotient and highest strain: only within section C. What happens elsewhere on the track does not count for these.
- Limits: derailment quotient `YQ` 0.8; lateral force `Y` 60 kN; axle bearing temperature 90 °C.
- Axle bearings: compare left with right on the same wheelset, over the whole run. More than 20 K between the two is a hot bearing, also when both are below 90 °C. The train may not go on with one.
- Track faults: vertical acceleration at an axle bearing beyond ±50 m/s² anywhere on the track, but not in section B (see `test-track.md`).

## 4. What the result has

A table with: speed in section C, highest `YQ_11L`, highest `Y_11L` in kN, highest `DMS_3` in µm/m, largest difference between the bearing temperatures of a wheelset in K. Below it the track faults with their kilometre, and in one sentence whether all limits are kept.
