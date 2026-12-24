# LiTS benchmark

Compares the size of LiTS files with storing the values as raw floats (as a microcontroller would do without compression) and with general-purpose compressors, for real and synthetic time series.

## Usage

All commands are run from the root directory of the repository.

    # download public datasets and convert local data from ../data
    python3 benchmark/download.py [dwd | air-quality | household-power | ecg | elf | intel-lab | nab | ampds2 | pamap2 | local ...]

    # generate synthetic datasets
    cargo run --release --bin lits-bench -- generate benchmark/data

    # run the benchmark (results as Markdown tables and CSV file)
    cargo run --release --bin lits-bench -- run --csv benchmark/results/results.csv benchmark/data \
        > benchmark/results/results.md

    # create charts from the results, one per group of datasets (requires matplotlib)
    python3 benchmark/plot.py benchmark/results/results.csv benchmark/results

All datasets are stored in `benchmark/data` (not part of the repository). Downloads are cached in `benchmark/data/raw` (about 850 MB in total, mostly PAMAP2 with 660 MB and AMPds2 with 130 MB). Files in the `data` directory of the repository are only read.

The results in `benchmark/results` are part of the repository, so that the effect of changes to the format can be compared with previous results (e.g. with `git diff` or by checking out an older version of the files).

## Current results

![Benchmark results: sensor and meter data](results/results-sensor.svg)

![Benchmark results: other benchmark datasets](results/results-other.svg)

The tables with all results (incl. block sizes and vectors vs. separate time series) are in [results/results.md](results/results.md).

`run` uses at most 500 000 rows per dataset by default (`--max-rows`). The external compressor (xz) can be skipped with `--no-external`, as it takes most of the time.

## Common CSV format

    time_s,temperature,humidity
    1700000000,23.1,45
    1700000600,23.2,

- First line: column names. The first column contains the timestamps as integers, with the unit given by its name: `time_<unit>` for absolute time since the Unix epoch (e.g. `time_s`, `time_ms`) or `time_rel_<unit>` for relative time since the beginning of the measurement (e.g. `time_rel_s`, `time_rel_ms`). Supported units: `s`, `ms`, `us`, `ns`, `min`, `h`, `d`, `week`, `month`, `year` (calendar units as the index of the period, as defined in the LiTS specification). Datasets without timestamps use `time_rel_s` with the sample number.
- Other columns: decimal numbers. Empty cells are missing values.
- Each value column is stored as a separate time series. If the file contains the comment line `# vector` (before the column names), all value columns are stored as one vector instead. This is only intended for similar data with the same quantity and unit (e.g. the axes of an accelerometer).
- Time series are periodic (fixed sampling interval, possibly with gaps), unless the file contains the comment line `# irregular`.
- Rows with the same timestamp as the previous row are dropped (same rule as in the LiTS encoder).

## Datasets

| Name | Source | Content |
|---|---|---|
| `dwd-00433-10min` | [DWD Open Data](https://opendata.dwd.de/climate_environment/CDC/observations_germany/climate/10_minutes/air_temperature/recent/) | 10-minute weather data (pressure, temperature, humidity, dew point) of Berlin-Tempelhof, last ~500 days |
| `uci-air-quality` | [UCI Air Quality](https://archive.ics.uci.edu/dataset/360/air+quality) | Hourly values of 13 gas sensors and weather, 2004-2005, many missing values |
| `uci-household-power` | [UCI Individual household electric power consumption](https://archive.ics.uci.edu/dataset/235/individual+household+electric+power+consumption) | 1-minute electricity data of a household with 7 channels, 2006-2010 |
| `physionet-ecg-100` | [PhysioNet MIT-BIH Arrhythmia Database](https://physionet.org/content/mitdb/1.0.0/) | 2-channel ECG with 360 Hz (ADC values, 11 bit) |
| `elf-*` | [Elf repository](https://github.com/Spatio-Temporal-Lab/elf/tree/dev/src/test/resources/ElfTestData) | Floating-point time series used in the evaluation of Chimp, Elf and ALP (weather, sensors, stock prices, bird migration), values only (time as sample number). Air-sensor (normalized values with 17 significant digits) and Bitcoin-price (no measurement, needs more digits than a float provides) are not used. |
| `intel-lab-mote31` | [Intel Berkeley Research Lab](https://db.csail.mit.edu/labdata/labdata.html) | Wireless sensor node (temperature, humidity, light, battery voltage), 2004, irregular timestamps with µs resolution (reduced to ms in the benchmark), gaps and a failing sensor. |
| `nab-*` | [Numenta Anomaly Benchmark](https://github.com/numenta/NAB) | Machine and room temperature, NYC taxi passengers, AWS CPU utilization and traffic speed (irregular) with anomalies (selection of 5 files). |
| `ampds2-*` | [AMPds2](https://dataverse.harvard.edu/dataset.xhtml?persistentId=doi:10.7910/DVN/FIE0S4) | 1-minute whole house meters of a house in Canada, 2012-2014: electricity (11 channels incl. energy counters), water and gas (counter and flow rates) |
| `uci-pamap2-101*` | [UCI PAMAP2 Physical Activity Monitoring](https://archive.ics.uci.edu/dataset/231/pamap2+physical+activity+monitoring) | Subject 101: heart rate (~9 Hz, missing values in between) and IMU temperatures with 100 Hz, 3-axis acceleration of the hand IMU as vector |
| `local-*` | `data/` (not public) | Own measurements (electricity meter, temperature) and daily minimum temperatures |
| `synth-*` | `lits-bench generate` | Synthetic signals: rare steps, 12-bit ADC readings with noise of about 1.5 LSB, energy counter, binary state, 50 Hz AC current, irregular timestamps with missing values, 3-axis accelerometer |

Datasets from other benchmarks (`elf-*` from the compression of floating-point values, `nab-*` from anomaly detection) are shown separately from the sensor and meter data.

Check the license of each dataset before redistributing it.

## Methods

All methods store the same data: each value is converted to a float (f32), as a microcontroller would typically store it, and irregular timestamps are reduced to millisecond resolution. The results are in bytes per value (total size divided by the number of samples and channels).

| Column | Description |
|---|---|
| Raw f32 | Values as 4-byte floats without compression (NaN for missing values). Periodic time series store only the values on their time grid (start time and interval are known), gaps in the timestamps are stored as NaN. Irregular time series additionally store a 4-byte timestamp per row (relative to the start, shared by all channels). |
| deflate 4 KiB | Raw f32 data compressed with deflate (level 9, [miniz_oxide](https://github.com/Frommi/miniz_oxide), a port of miniz which is also included in the ESP32 ROM) in independent chunks of 4 KiB, as a microcontroller would compress the data before writing it to flash memory |
| xz | Raw f32 data of the whole dataset compressed with `xz -9`, as an upper bound for general-purpose compression (only possible with plenty of memory) |
| LiTS | LiTS file with scaled integers and blocks of 1 KiB |
| LiTS vs. raw | Size of LiTS compared to raw f32 |

The detail tables show LiTS with blocks of 256 B and 4 KiB, with values as floats instead of scaled integers, and with all channels stored as one vector (with a common scaling factor) or as separate time series (each with its own scaling factor). All other LiTS results use the layout of the dataset (vector or separate time series). The sizes of separate time series are summed up.

For the scaled integers, the decimal places are taken from the shortest decimal representation of each float (e.g. `23.1` for the float nearest to 23.1), so the scaled integers represent exactly the same values as the floats. Values in the source data with more digits than a float provides (e.g. large counters) are therefore rounded in the same way for all methods. Apart from this, the values are used as published, even if they have more decimal places than the resolution of the measurement. Such datasets (calculated, averaged or calibrated values, see `EXCESS_DIGITS` in `lits-bench/src/main.rs`) are marked with `*` in the results, because rounding to the actual resolution would reduce the size of LiTS considerably.

LiTS files include the file framing (magic bytes, end of block marker and CRC). Each LiTS file is decoded again and compared with the input values.
