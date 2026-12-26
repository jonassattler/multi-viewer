# Rail test runs: what is known to be wrong with the sensors of each vehicle

- V1: `T_LA12L` is broken since 2026-01-20 and shows 0. Leave it out.
- V2: the amplifier of `p_BC` was set to half its range from 2026-03-02 to 2026-03-27. In runs of those days the pressure is twice what the file says.
- V3: `a_LA11L_z` was mounted upside down until 2026-02-10: turn its sign around in runs before that.
