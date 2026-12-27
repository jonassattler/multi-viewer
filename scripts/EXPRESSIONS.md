# Expressions

The two Standard Tools called *Expression* calculate with a [list of series](README.md#a-list-of-series), one a
time series and one an analysis with an x axis of its own. What they calculate is Python, written into one
of their settings:

| | |
|---|---|
| `series[0] * series[1]` | By their numbers in the list |
| `2 * np.pi / 60 * speed * torque / 1000` | By their aliases, where these are Python names |
| `series["Oil temp"] - series["Engine/Water"]` | By any alias or name, [as in a script](README.md#a-list-of-series) |
| `np.hypot(ax, ay)` | With the functions of numpy |
| `np.where(speed > 5, torque, np.nan)` | Only where something is so, with a gap elsewhere |
| `np.where(speed > 5 and gear == 3, 1, 0)` | `and`, `or` and `not` are sample by sample here, and so is `0 < speed < 5` |
| `speed - np.nanmean(speed[t < 2])` | `t` is the time of each sample |
| `np.gradient(speed, t)`, `np.nancumsum(flow) * 0.1` | A slope, a sum up to each sample |
| `np.sum(series, axis=0)`, `np.nanmax(series[1:], axis=0)` | Of all series of the list, or of some |
| `np.where(state == "Drive", speed, np.nan)` | A text can be compared |
| `status["errors"]["count"] > 0` | A field of a compound |
| `np.abs(z)`, `z.real` | What can be plotted of a complex number |

- An alias is a Python name if it has only letters, digits and `_`, and does not begin with a digit. One
  that is `t`, `np` or `series` has to be written as `series["t"]`.
- The times of all of them have to be the same, or *Different times* says
  [how they are brought together](README.md#series-with-different-times), before anything is calculated.
- The time series needs one value for each point in time. A single number is that all the time. `np.diff`
  gives one less than it was given: take `np.diff(speed, prepend=speed[0])` or `np.gradient`.
- In the analysis `x` and `y` have to be as many as one another, however many that is. So
  `np.abs(np.fft.rfft(series[0]))` over `np.fft.rfftfreq(len(t), t[1] - t[0])` is a spectrum.
- It is calculated with the numbers as they are in the file. Units are not converted, and the one of the
  result is what you set it to.
- NaN is a sample without a value, and what is calculated with it is NaN. `np.nanmean` and the others with
  `nan` in their name leave it out.

Not all of Python is there: nothing that reads or writes a file, imports a module or runs a program, no
loops and no functions of your own. For these write a script. What there is:

| | |
|---|---|
| Between two values | `+ - * / // % ** @`, `< <= > >= == !=`, `and or not`, `& \| ^ ~ << >>`. The last five are for whole numbers and conditions: `series[0].astype("int") & 4`. |
| Without `np.` | `abs`, `min`, `max`, `sum`, `round`, `len`: `max(a, b)` is the larger one of each sample, and `max(a)` the largest of all |
| Constants | `np.pi`, `np.e`, `np.euler_gamma`, `np.nan`, `np.inf`, `np.newaxis` |
| Rounding, sign | `np.abs` `np.absolute` `np.around` `np.ceil` `np.clip` `np.copysign` `np.fabs` `np.floor` `np.heaviside` `np.nan_to_num` `np.negative` `np.positive` `np.reciprocal` `np.rint` `np.round` `np.sign` `np.signbit` `np.trunc` |
| Powers, logarithms | `np.cbrt` `np.exp` `np.exp2` `np.expm1` `np.float_power` `np.log` `np.log10` `np.log1p` `np.log2` `np.logaddexp` `np.logaddexp2` `np.power` `np.sqrt` `np.square` |
| Angles | `np.arccos` `np.arccosh` `np.arcsin` `np.arcsinh` `np.arctan` `np.arctan2` `np.arctanh` `np.cos` `np.cosh` `np.deg2rad` `np.degrees` `np.hypot` `np.rad2deg` `np.radians` `np.sin` `np.sinc` `np.sinh` `np.tan` `np.tanh` `np.unwrap` |
| Arithmetic by name | `np.add` `np.divide` `np.divmod` `np.floor_divide` `np.fmod` `np.mod` `np.multiply` `np.remainder` `np.subtract` `np.true_divide` |
| Conditions | `np.all` `np.allclose` `np.any` `np.array_equal` `np.equal` `np.greater` `np.greater_equal` `np.isclose` `np.isfinite` `np.isin` `np.isinf` `np.isnan` `np.less` `np.less_equal` `np.logical_and` `np.logical_not` `np.logical_or` `np.logical_xor` `np.not_equal` `np.select` `np.where` |
| Bits | `np.bitwise_and` `np.bitwise_or` `np.bitwise_xor` `np.invert` `np.left_shift` `np.right_shift` |
| Of all values, or along an axis | `np.amax` `np.amin` `np.average` `np.count_nonzero` `np.max` `np.mean` `np.median` `np.min` `np.nanmax` `np.nanmean` `np.nanmedian` `np.nanmin` `np.nanpercentile` `np.nanprod` `np.nanquantile` `np.nanstd` `np.nansum` `np.nanvar` `np.percentile` `np.prod` `np.ptp` `np.quantile` `np.std` `np.sum` `np.var` |
| The larger or smaller of two | `np.fmax` `np.fmin` `np.maximum` `np.minimum` |
| Where something is | `np.argmax` `np.argmin` `np.argsort` `np.argwhere` `np.digitize` `np.flatnonzero` `np.nanargmax` `np.nanargmin` `np.nonzero` `np.searchsorted` |
| Along the samples | `np.convolve` `np.correlate` `np.cumprod` `np.cumsum` `np.diff` `np.ediff1d` `np.gradient` `np.interp` `np.nancumprod` `np.nancumsum` `np.trapezoid` `np.trapz` |
| Counting, sorting | `np.bincount` `np.histogram` `np.histogram_bin_edges` `np.intersect1d` `np.sort` `np.unique` |
| Together | `np.corrcoef` `np.cov` `np.cross` `np.dot` `np.einsum` `np.inner` `np.matmul` `np.outer` `np.vdot` |
| Polynomials | `np.polyder` `np.polyfit` `np.polyint` `np.polyval` `np.vander` |
| Windows | `np.bartlett` `np.blackman` `np.hamming` `np.hanning` `np.kaiser` |
| Complex numbers | `np.angle` `np.conj` `np.conjugate` `np.imag` `np.real` `np.real_if_close` |
| Making and forming arrays | `np.append` `np.arange` `np.array` `np.atleast_1d` `np.broadcast_to` `np.column_stack` `np.concatenate` `np.expand_dims` `np.flip` `np.full` `np.full_like` `np.hstack` `np.linspace` `np.logspace` `np.moveaxis` `np.ones` `np.ones_like` `np.outer` `np.pad` `np.ravel` `np.repeat` `np.reshape` `np.roll` `np.rot90` `np.squeeze` `np.stack` `np.swapaxes` `np.take` `np.tile` `np.transpose` `np.tril` `np.triu` `np.vstack` `np.zeros` `np.zeros_like` |
| Fourier transforms | `np.fft.fft` `np.fft.fft2` `np.fft.fftfreq` `np.fft.fftshift` `np.fft.hfft` `np.fft.ifft` `np.fft.ifftshift` `np.fft.ihfft` `np.fft.irfft` `np.fft.rfft` `np.fft.rfftfreq` |
| Linear algebra | `np.linalg.cond` `np.linalg.det` `np.linalg.eigh` `np.linalg.eigvals` `np.linalg.eigvalsh` `np.linalg.inv` `np.linalg.lstsq` `np.linalg.norm` `np.linalg.pinv` `np.linalg.solve` `np.linalg.svd` |
| Of a function of two values | `np.maximum.accumulate(a)`, the largest up to each sample; `.reduce` and `.outer` as well |
| Of an array | `a[t > 5]`, `a[::2]`, `a.real`, `a.imag`, `a.size`, `a.shape`, `a.ndim`, `a.T`, and the methods `all` `any` `argmax` `argmin` `argsort` `astype` `clip` `conj` `conjugate` `copy` `cumprod` `cumsum` `diagonal` `dot` `max` `mean` `min` `nonzero` `prod` `ravel` `repeat` `reshape` `round` `searchsorted` `squeeze` `std` `sum` `swapaxes` `take` `transpose` `var` |

What each does is in the [documentation of numpy](https://numpy.org/doc/stable/reference/routines.html).
