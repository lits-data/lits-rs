# LiTS benchmark

Compares the size of LiTS files with other compression methods for real and synthetic time series.

## Usage

All commands are run from the root directory of the repository.

    # download public datasets and convert local data from ../data
    python3 benchmark/download.py [dwd | air-quality | household-power | ecg | elf | intel-lab | nab | ampds2 | pamap2 | local ...]

    # generate synthetic datasets
    cargo run --release --bin lits-bench -- generate benchmark/data

    # run the benchmark (results as Markdown table and CSV file)
    cargo run --release --bin lits-bench -- run --csv benchmark/results/results.csv benchmark/data \
        > benchmark/results/results.md

    # create a chart from the results (requires matplotlib)
    python3 benchmark/plot.py benchmark/results/results.csv benchmark/results/results.svg

All datasets are stored in `benchmark/data` (not part of the repository). Downloads are cached in `benchmark/data/raw` (about 850 MB in total, mostly PAMAP2 with 660 MB and AMPds2 with 130 MB). Files in the `data` directory of the repository are only read.

The results in `benchmark/results` are part of the repository, so that the effect of changes to the format can be compared with previous results (e.g. with `git diff` or by checking out an older version of the files).

## Current results

![Benchmark results](results/results.svg)

The full table with all methods is in [results/results.md](results/results.md).

`run` uses at most 500 000 rows per dataset by default (`--max-rows`). The external compressors (gzip, xz, zstd) can be skipped with `--no-external`, as they take most of the time.

## Common CSV format

    time_s,temperature,humidity
    1700000000,23.1,45
    1700000600,23.2,

- First line: column names. The first column contains the timestamps as integers, with the unit given by its name: `time_s`, `time_ms`, `time_us`, `time_ns` (absolute time since the Unix epoch) or `time_n` (relative sample number).
- Other columns: decimal numbers. Empty cells are missing values.
- Each value column is stored as a separate time series. If the file contains the comment line `# vector` (before the column names), all value columns are stored as one vector instead. This is only intended for similar data with the same quantity and unit (e.g. the axes of an accelerometer).
- Rows with the same timestamp as the previous row are dropped (same rule as in the LiTS encoder).

## Datasets

| Name | Source | Content |
|---|---|---|
| `dwd-00433-10min` | [DWD Open Data](https://opendata.dwd.de/climate_environment/CDC/observations_germany/climate/10_minutes/air_temperature/recent/) | 10-minute weather data (pressure, temperature, humidity, dew point) of Berlin-Tempelhof, last ~500 days |
| `uci-air-quality` | [UCI Air Quality](https://archive.ics.uci.edu/dataset/360/air+quality) | Hourly values of 13 gas sensors and weather, 2004-2005, many missing values |
| `uci-household-power` | [UCI Individual household electric power consumption](https://archive.ics.uci.edu/dataset/235/individual+household+electric+power+consumption) | 1-minute electricity data of a household with 7 channels, 2006-2010 |
| `physionet-ecg-100` | [PhysioNet MIT-BIH Arrhythmia Database](https://physionet.org/content/mitdb/1.0.0/) | 2-channel ECG with 360 Hz (ADC values, 11 bit) |
| `elf-*` | [Elf repository](https://github.com/Spatio-Temporal-Lab/elf/tree/dev/src/test/resources/ElfTestData) | Floating-point time series used in the evaluation of Chimp, Elf and ALP (weather, sensors, stock prices, bird migration), values only (time as sample number) |
| `intel-lab-mote31` | [Intel Berkeley Research Lab](https://db.csail.mit.edu/labdata/labdata.html) | Wireless sensor node (temperature, humidity, light, battery voltage), 2004, irregular timestamps with µs resolution, gaps and a failing sensor |
| `nab-*` | [Numenta Anomaly Benchmark](https://github.com/numenta/NAB) | Machine and room temperature, NYC taxi passengers, AWS CPU utilization and traffic speed with anomalies (selection of 5 files) |
| `ampds2-*` | [AMPds2](https://dataverse.harvard.edu/dataset.xhtml?persistentId=doi:10.7910/DVN/FIE0S4) | 1-minute whole house meters of a house in Canada, 2012-2014: electricity (11 channels incl. energy counters), water and gas (counter and flow rates) |
| `uci-pamap2-101*` | [UCI PAMAP2 Physical Activity Monitoring](https://archive.ics.uci.edu/dataset/231/pamap2+physical+activity+monitoring) | Subject 101: heart rate (~9 Hz, missing values in between) and IMU temperatures with 100 Hz, 3-axis acceleration of the hand IMU as vector |
| `local-*` | `data/` (not public) | Own measurements (electricity meter, temperature) and daily minimum temperatures |
| `synth-*` | `lits-bench generate` | Synthetic signals: rare steps, room temperature, energy counter, binary state, 50 Hz AC current, irregular timestamps with missing values, 3-axis accelerometer |

Check the license of each dataset before redistributing it.

## Methods

All results are in bytes per value (total size divided by the number of samples and channels).

| Column | Description |
|---|---|
| Raw | Binary with 8-byte timestamp and 8-byte double per value |
| CSV gz / CSV xz | CSV file compressed with `gzip -9` / `xz -9` |
| bin zst / bin xz | Raw binary compressed with `zstd -19` / `xz -9` |
| Gorilla f64 | Gorilla encoding (bit-level) of each channel as separate series with values as doubles (as in the Gorilla paper) |
| Gorilla f32 | Same encoding applied to values as floats (only if all values fit into a float without changing their decimal value) |
| LiTS f64 / f32 | LiTS file with values as doubles / floats (f32 only if the values fit, see above), 1 KiB blocks |
| LiTS int 256 / 1k / 4k | LiTS file with scaled integers (number of decimal places of the CSV values after rounding to 15 significant digits, see below), blocks of 256 B / 1 KiB / 4 KiB |
| LiTS int vector / separate | Like LiTS int 1k, but with all channels stored as one vector (with a common scaling factor) / as separate time series (each with its own scaling factor), independent of the `# vector` marker |

All LiTS columns except "vector / separate" use the layout of the dataset (vector or separate time series). The sizes of separate time series are summed up.

For the scaled integers, each value is rounded to 15 significant digits (the precision of a double) and trailing zeros are ignored. Every decimal number with up to 15 significant digits is restored exactly from its nearest double, so only longer numbers are changed, which are usually artifacts of binary floating point in the source data (e.g. `74.93588199999998` in NAB is stored as `74.935882`). Without rounding, a few such values would determine the scaling factor of the whole time series.

LiTS files include the file framing (magic bytes, end of block marker and CRC). Each LiTS file is decoded again and compared with the original values.
