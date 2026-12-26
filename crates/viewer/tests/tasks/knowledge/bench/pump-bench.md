# Pump test bench: signals and rules for the files that begin with PPS_

- `Q_1` and `Q_2` are the flows of pump 1 and pump 2 in l/min. The files have no unit for them
- `n_P` is the speed of the pumps in 1/min, `p_D` the pressure behind them in bar, `T_OEL` the temperature of the oil
- The flow meters need 30 s from when the pumps start (`n_P` above 100) until they are right, and show far too much before that. Leave those 30 s out of whatever is said of a flow
- A pump is worn if its flow at 1500 1/min is below 55 l/min
