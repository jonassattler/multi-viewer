# MDF specification coverage

This table lists what the crate reads and which tests cover it. The tests come in four kinds:

- **ref**: `tests/reference.rs`. Files written by asammdf 8.8 (and python-can). Every channel is
  compared with what asammdf reads from the same file, using the dumps in
  `testdata/generated/mdf/*.json`.
- **feat**: `tests/features.rs`. Files from the crate's own test writer (`mdf::writer`). These
  cover layouts asammdf cannot write. Values are checked against what was written.
- **robust**: `tests/robustness.rs`. Truncated, overwritten and random files must never panic.
- **ext**: `tests/external.rs` (`--ignored`). Public real-world logs, compared with asammdf (see
  `testdata/README.md`).

## Versions and file structure

| Feature | Status | Tests |
|---|---|---|
| MDF 3.00–3.31: ID, HD (date/time strings or 3.20+ timestamp with UTC offset), TX, DG, CG, CN, CC, CE | ✔ | ref (3.10, 3.30), feat `mdf3_files` |
| MDF 3 byte order (ID block) and code page (3.30+) | ✔ | feat `mdf3_files` (big-endian), `mdf3_code_page_texts` (cp1252) |
| MDF 3 record IDs before, or before and after, each record; unsorted data groups | ✔ | feat `mdf3_files` (0/1/2 IDs) |
| MDF 3 long names (TX) and display names; CE sources (DIM, Vector CAN) | ✔ | feat `mdf3_files` |
| MDF 3 PR, TR (trigger) blocks | read past, not exposed | — |
| MDF 4.00–4.30: ID, HD, FH, DG, CG, SI, CN, CC, CA, TX, MD | ✔ | ref (4.00/4.10/4.20/4.30) |
| HD/CG/CN/SI comments: XML parsed, `TX` as the comment, `common_properties` flattened to key/value pairs | ✔ | feat `metadata_attachments_and_events`, unit tests in `text.rs` |
| AT: embedded, deflate-compressed, external file | ✔ | feat `metadata_attachments_and_events` |
| EV (with parent links), FH history | ✔ | feat `metadata_attachments_and_events` |
| CH (channel hierarchy) | not read | — |
| Unfinalised files (`UnFinMF`): counts recomputed from the data, warning issued | ✔ | feat `unfinalised_files_are_recounted`, ext (CANedge logs) |
| Loops and dangling links in linked lists | guarded, warning issued | robust |

## Data storage (MDF 4)

| Feature | Status | Tests |
|---|---|---|
| DT single block | ✔ | ref, feat |
| DL lists (records split anywhere across blocks), HL headers | ✔ | feat `any_layout_round_trips` (random block sizes, lists per HL) |
| DZ deflate (0) and transposed deflate (1) | ✔ | ref `v4x0_deflate`/`_transposed`, feat (random) |
| DZ zstd (2/3) and lz4 (4/5), MDF 4.30 | ✔ | ref `v430_*` |
| Sorted data groups | ✔ | all |
| Unsorted data groups, record IDs of 1/2/4/8 bytes, one index pass per data group | ✔ | feat `vlsd_channel_groups_and_max_length_data`, `any_layout_round_trips` |
| Invalidation bits, "all invalid" channel flag | ✔ | ref `*_text_bytes`, feat `invalidation_bits_and_column_storage` |
| VLSD through SD blocks (also split over DL and compressed) | ✔ | ref `*_text_bytes`, feat `vlsd_in_signal_data_lists` |
| VLSD channel groups (CG flag bit 0) in unsorted data groups | ✔ | feat `vlsd_channel_groups_and_max_length_data`, ext (CANedge CAN FD data bytes) |
| MLSD (length in another channel) | ✔ | feat `vlsd_channel_groups_and_max_length_data` |
| LD/DV/DI column storage (MDF 4.20) | ✔ | feat `invalidation_bits_and_column_storage` |
| RD/RV/RI reduction blocks | accepted as data containers, sample reduction not exposed | — |
| Range reads (`read(.., Some(a..b))`) equal slices of the full read | ✔ | feat `vlsd_in_signal_data_lists`, `any_layout_round_trips` |

## Channels and data types

| Feature | Status | Tests |
|---|---|---|
| Unsigned/signed integers of 1–64 bits at bit offsets 0–7, little and big endian | ✔ | feat `integers_at_every_bit_position_and_order` (all 2048 combinations), `any_layout_round_trips` |
| Floats: f16, f32, f64, both byte orders | ✔ | feat `floats_and_complex_numbers`, ref |
| Complex (MDF 4.20), both byte orders | ✔ | feat `floats_and_complex_numbers` |
| Strings: Latin-1, UTF-8, UTF-16 LE/BE (fixed length and VLSD); MDF 3 code pages | ✔ | feat `fixed_length_text_and_bytes`, ref `*_text_bytes` |
| Byte arrays | ✔ | feat, ref |
| MIME sample/stream, CANopen date/time | read as bytes, not decoded | — |
| Master channels (time, angle, distance, index); virtual masters and virtual data channels | ✔ (virtual: record index through the conversion) | ref, feat `virtual_master_and_data_channels` |
| Remote masters (CG flag bit 3) | resolved; no test file yet | — |
| Structures (composition with CN children) | ✔ | feat `structures_and_arrays`, ref `*_arrays_structs`, ref `can_bus_logging` |
| CA arrays with fixed dimensions, row- and column-major, invalidation bit base, axis values: each element becomes a channel `name[i][j]` (≤ 65536 elements) | ✔ | feat `structures_and_arrays`, ref `array_elements_follow_the_layout` |
| CA dynamic sizes, look-up tables with axis channels, nested CA | the parent array is read as bytes | — |
| Bus logging groups (`CAN_DataFrame`, `LIN_Frame` ... compositions, CG bus event flags) | ✔ (as structures) | ref `can_bus_logging`, ext |

## Conversions

| Feature | Status | Tests |
|---|---|---|
| 1:1, linear | ✔ | ref, feat `every_conversion` |
| Rational, algebraic (own expression parser, MDF 3 formula syntax too) | ✔ | ref, feat, unit tests in `expr.rs` |
| Value→value with and without interpolation | ✔ | ref, feat |
| Range→value (integer input: inclusive upper bound; float input: exclusive) | ✔ | feat `every_conversion`, ref `integer_ranges_follow_the_standard` |
| Value→text and range→text, with texts, nested conversions, nil references and defaults | ✔ | ref, feat `every_conversion` |
| Text→value, text→text | ✔ | feat `every_conversion` |
| Bitfield text (MDF 4.20) | ✔ | feat `every_conversion` |
| Unit of the conversion used when the channel has none | ✔ | feat `every_conversion` |
| MDF 3: polynomial, exponential, logarithmic, rational, formula, tables, value/range→text | ✔ | ref `v3x0_conversions_text`, feat `mdf3_files` |
| MDF 3 date (132) and time (133) conversions | raw values, marked unsupported | — |

## Where asammdf 8.8.35 disagrees with the standard

The reference tests document these cases. Here the crate follows the standard:

1. **Integer range→value/text**: asammdf matches integer input against `[lower, upper)`, and
   values in `[upper_i, lower_{i+1})` fall into range `i`. The standard makes integer ranges
   inclusive, `[lower, upper]`. Covered by `integer_ranges_follow_the_standard`.
2. **Array elements**: for the 2×3 `matrix` fixture, asammdf reads row 1 with the wrong stride
   (`matrix[1][0]` is 2.0, but the file holds 3.0). Covered by `array_elements_follow_the_layout`.
3. **Mixed numeric/text conversion results**: asammdf turns the text results into NaN. The crate
   returns both kinds (`Phys::Num` / `Phys::Text`).
4. **Variable-length bytes**: asammdf pads every value with zeros to the longest one. The crate
   returns each value at its stored length.
