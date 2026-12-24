#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0

"""Downloads public datasets and converts them into the common benchmark CSV format.

Local data files from the `data` directory of the repository are converted as well (they are
only read, never modified). See README.md in this directory for the format and the datasets.
"""

import argparse
import calendar
import csv
import gzip
import io
import shutil
import time
import urllib.request
import zipfile
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parent


def fetch(url, path, retries=3):
    """Downloads `url` to `path` (cached), retrying incomplete downloads"""
    if path.exists():
        return path
    path.parent.mkdir(parents=True, exist_ok=True)
    part = path.with_name(path.name + ".part")
    for attempt in range(1, retries + 1):
        print(f"  downloading {url} (attempt {attempt})")
        try:
            # streamed into a temporary file, as some downloads have several 100 MB
            # some servers (e.g. Harvard Dataverse) reject the default user agent of urllib
            request = urllib.request.Request(url, headers={"User-Agent": "lits-benchmark"})
            with urllib.request.urlopen(request, timeout=300) as response, open(part, "wb") as f:
                shutil.copyfileobj(response, f, 1 << 20)
            if path.suffix == ".zip" and not zipfile.is_zipfile(part):
                raise IOError("incomplete zip file")
            part.replace(path)
            return path
        except Exception as e:  # noqa: BLE001 - retry on any download error
            print(f"  failed: {e}")
            time.sleep(5)
    raise RuntimeError(f"download of {url} failed")


def write_csv(path, header, rows, vector=False, irregular=False):
    """Writes a CSV file in the common format. `vector` marks similar channels (same quantity
    and unit), which are stored as one vector instead of separate time series. `irregular`
    marks time series without a fixed sampling interval."""
    with open(path, "w", newline="") as f:
        if vector:
            f.write("# vector\n")
        if irregular:
            f.write("# irregular\n")
        f.write(",".join(header) + "\n")
        count = 0
        for row in rows:
            f.write(",".join(row) + "\n")
            count += 1
    print(f"  wrote {path} ({count} rows)")


def utc_seconds(dt):
    """Seconds since the Unix epoch, treating naive local times as UTC"""
    return str(calendar.timegm(dt.timetuple()))


def dwd_10min(out, raw, station="00433"):
    """German weather service (DWD), 10-minute values of the last ~500 days (station 433:
    Berlin-Tempelhof): pressure, temperature, humidity, dew point"""
    url = (
        "https://opendata.dwd.de/climate_environment/CDC/observations_germany/climate/"
        f"10_minutes/air_temperature/recent/10minutenwerte_TU_{station}_akt.zip"
    )
    with zipfile.ZipFile(fetch(url, raw / f"dwd-tu-{station}.zip")) as z:
        name = next(n for n in z.namelist() if n.startswith("produkt"))
        lines = z.read(name).decode("latin-1").splitlines()
    columns = [c.strip() for c in lines[0].split(";")]
    selected = ["PP_10", "TT_10", "RF_10", "TD_10"]
    idx = [columns.index(c) for c in selected]
    t_idx = columns.index("MESS_DATUM")

    def rows():
        for line in lines[1:]:
            cells = [c.strip() for c in line.split(";")]
            if len(cells) < len(columns):
                continue
            # timestamps are in UTC
            t = utc_seconds(datetime.strptime(cells[t_idx], "%Y%m%d%H%M"))
            yield [t] + ["" if cells[i] == "-999" else cells[i] for i in idx]

    write_csv(
        out / f"dwd-{station}-10min.csv",
        ["time_s", "pressure", "temperature", "humidity", "dew_point"],
        rows(),
    )


def uci_air_quality(out, raw):
    """UCI Air Quality: hourly values of 13 gas sensors and weather in an Italian city
    (2004-2005), missing values marked with -200"""
    url = "https://archive.ics.uci.edu/static/public/360/air+quality.zip"
    with zipfile.ZipFile(fetch(url, raw / "uci-air-quality.zip")) as z:
        text = z.read("AirQualityUCI.csv").decode("latin-1")
    reader = csv.reader(io.StringIO(text), delimiter=";")
    header = next(reader)[2:15]

    def rows():
        for cells in reader:
            if not cells or not cells[0]:
                continue
            # local time, the duplicate hour at the end of DST is dropped by the benchmark
            dt = datetime.strptime(f"{cells[0]} {cells[1]}", "%d/%m/%Y %H.%M.%S")
            values = [c.replace(",", ".") for c in cells[2:15]]
            yield [utc_seconds(dt)] + ["" if v in ("-200", "-200.0") else v for v in values]

    names = [h.replace("(", "_").replace(")", "").replace(".", "_") for h in header]
    write_csv(out / "uci-air-quality.csv", ["time_s"] + names, rows())


def uci_household_power(out, raw):
    """UCI Individual household electric power consumption: 1-minute values of a household
    near Paris (2006-2010) with 7 channels, missing values marked with ?"""
    url = (
        "https://archive.ics.uci.edu/static/public/235/"
        "individual+household+electric+power+consumption.zip"
    )
    with zipfile.ZipFile(fetch(url, raw / "uci-household-power.zip")) as z:
        text = z.read("household_power_consumption.txt").decode("latin-1")
    lines = text.splitlines()
    header = lines[0].split(";")[2:]

    def rows():
        for line in lines[1:]:
            cells = line.split(";")
            if len(cells) < 9:
                continue
            dt = datetime.strptime(f"{cells[0]} {cells[1]}", "%d/%m/%Y %H:%M:%S")
            yield [utc_seconds(dt)] + ["" if c == "?" else c for c in cells[2:]]

    write_csv(out / "uci-household-power.csv", ["time_s"] + header, rows())


def physionet_ecg(out, raw, record="100"):
    """PhysioNet MIT-BIH Arrhythmia Database: 30 minutes of a 2-channel ECG with 360 Hz and
    11-bit resolution (ADC values, time as sample number)"""
    url = f"https://physionet.org/files/mitdb/1.0.0/{record}.dat"
    data = fetch(url, raw / f"mitdb-{record}.dat").read_bytes()

    def signed12(v):
        return v - 4096 if v >= 2048 else v

    def rows():
        # format 212: two 12-bit samples in 3 bytes
        for n, i in enumerate(range(0, len(data) - 2, 3)):
            b0, b1, b2 = data[i], data[i + 1], data[i + 2]
            s0 = signed12(b0 | ((b1 & 0x0F) << 8))
            s1 = signed12(b2 | ((b1 & 0xF0) << 4))
            yield [str(n), str(s0), str(s1)]

    write_csv(out / f"physionet-ecg-{record}.csv", ["time_rel_s", "mlii", "v5"], rows(), vector=True)


# time series of the datasets used for the evaluation of Chimp, Elf and ALP (copy in the Elf
# repository), without POI and city coordinates and other data that isn't a time series, and
# without Air-sensor (normalized values with 17 significant digits without a physical
# resolution) and Bitcoin-price (no measurement, needs more digits than a float provides)
ELF_DATASETS = [
    "Air-pressure", "Basel-temp", "Basel-wind", "Bird-migration", "City-temp",
    "Dew-point-temp", "IR-bio-temp", "PM10-dust", "Stocks-DE", "Stocks-UK", "Stocks-USA",
    "Wind-Speed",
]

def elf(out, raw):
    """Floating-point time series used in the evaluation of Chimp, Elf and ALP (weather,
    stock prices, sensors). Values only, one per line (time as sample number), missing values
    marked with an empty string"""
    base = (
        "https://raw.githubusercontent.com/Spatio-Temporal-Lab/elf/dev/"
        "src/test/resources/ElfTestData/"
    )
    for name in ELF_DATASETS:
        path = fetch(f"{base}{name}.csv", raw / "elf" / f"{name}.csv")
        lines = path.read_text().splitlines()
        rows = ([str(n), "" if v == '""' else v] for n, v in enumerate(lines) if v)
        write_csv(out / f"elf-{name.lower()}.csv", ["time_rel_s", "value"], rows)


def intel_lab(out, raw, mote="31"):
    """Intel Berkeley Research Lab: wireless sensor network with 54 motes (2004), readings
    about every 30 s with gaps and faulty sensors. Mote 31 has the most readings"""
    url = "https://db.csail.mit.edu/labdata/data.txt.gz"
    with gzip.open(fetch(url, raw / "intel-lab.txt.gz"), "rt") as f:
        # date time epoch moteid temperature humidity light voltage, missing values as
        # empty fields (separated by single spaces)
        readings = [cells for cells in (line.rstrip("\n").split(" ") for line in f)
                    if len(cells) == 8 and cells[3] == mote]

    def rows():
        for cells in readings:
            # local time (PST), timestamps with microseconds (fraction omitted if zero)
            time_of_day = cells[1] if "." in cells[1] else cells[1] + ".0"
            dt = datetime.strptime(f"{cells[0]} {time_of_day}", "%Y-%m-%d %H:%M:%S.%f")
            yield int(utc_seconds(dt)) * 1_000_000 + dt.microsecond, cells[4:8]

    # the file isn't sorted by time
    sorted_rows = ([str(t)] + values for t, values in sorted(rows(), key=lambda r: r[0]))
    write_csv(
        out / f"intel-lab-mote{mote}.csv",
        ["time_us", "temperature", "humidity", "light", "voltage"],
        sorted_rows,
        irregular=True,
    )


NAB_DATASETS = [
    # (source, name, irregular timestamps)
    ("realKnownCause/machine_temperature_system_failure", "machine-temperature", False),
    ("realKnownCause/ambient_temperature_system_failure", "ambient-temperature", False),
    ("realKnownCause/nyc_taxi", "nyc-taxi", False),
    ("realAWSCloudwatch/ec2_cpu_utilization_24ae8d", "ec2-cpu", False),
    ("realTraffic/speed_6005", "traffic-speed", True),
]


def nab(out, raw):
    """Numenta Anomaly Benchmark (NAB): real time series with anomalies (machine and room
    temperature, taxi passengers, server CPU utilization, traffic speed)"""
    base = "https://raw.githubusercontent.com/numenta/NAB/master/data/"
    for source, name, irregular in NAB_DATASETS:
        path = fetch(f"{base}{source}.csv", raw / "nab" / f"{name}.csv")
        with open(path, newline="") as f:
            reader = csv.reader(f)
            next(reader)
            rows = [
                [utc_seconds(datetime.strptime(r[0], "%Y-%m-%d %H:%M:%S")), r[1]]
                for r in reader
                if len(r) >= 2
            ]
        write_csv(out / f"nab-{name}.csv", ["time_s", "value"], rows, irregular=irregular)


AMPDS2_FILES = [
    # (Dataverse file ID, name)
    (2741423, "electricity"),
    (2699405, "water"),
    (2699403, "gas"),
]


def ampds2(out, raw):
    """AMPds2 (Almanac of Minutely Power dataset): 1-minute values of the whole house meters
    of a house in Canada (2012-2014). Electricity with voltage, current, frequency, power
    factors, power and energy counters, water and gas with counter and flow rates"""
    for file_id, name in AMPDS2_FILES:
        url = f"https://dataverse.harvard.edu/api/access/datafile/{file_id}?format=original"
        path = fetch(url, raw / "ampds2" / f"{name}.csv")
        with open(path, newline="") as f:
            reader = csv.reader(f)
            header = next(reader)
            # timestamps are already in Unix time (column unix_ts)
            rows = [r for r in reader if len(r) == len(header)]
        write_csv(out / f"ampds2-{name}.csv", ["time_s"] + header[1:], rows)


def uci_pamap2(out, raw, subject="101"):
    """UCI PAMAP2 Physical Activity Monitoring: 3 IMUs (hand, chest, ankle) with 100 Hz and a
    heart rate monitor with ~9 Hz (missing values in between) during different activities"""
    url = "https://archive.ics.uci.edu/static/public/231/pamap2+physical+activity+monitoring.zip"
    with zipfile.ZipFile(fetch(url, raw / "uci-pamap2.zip")) as z:
        with zipfile.ZipFile(z.open("PAMAP2_Dataset.zip")) as inner:
            name = f"PAMAP2_Dataset/Protocol/subject{subject}.dat"
            lines = inner.read(name).decode().splitlines()

    def time_ms(cells):
        # timestamps in seconds with 2 decimal places
        return str(round(float(cells[0]) * 1000))

    def value(cell):
        return "" if cell == "NaN" else cell

    # columns: timestamp, activity, heart rate, then 17 columns per IMU (temperature,
    # 3D acceleration with +-16 g, 3D acceleration with +-6 g, 3D gyroscope, 3D magnetometer,
    # orientation)
    table = [line.split(" ") for line in lines if line]
    write_csv(
        out / f"uci-pamap2-{subject}.csv",
        ["time_ms", "heart_rate", "temp_hand", "temp_chest", "temp_ankle"],
        ([time_ms(c), value(c[2]), value(c[3]), value(c[20]), value(c[37])] for c in table),
    )
    write_csv(
        out / f"uci-pamap2-{subject}-acc-hand.csv",
        ["time_ms", "x", "y", "z"],
        ([time_ms(c)] + [value(v) for v in c[4:7]] for c in table),
        vector=True,
    )


def local(out, raw):
    """Local data files from the data directory of the repository"""
    data = REPO / "data"
    for pattern, name in [
        ("electricity-*.csv", "local-electricity"),
        ("temp-humidity-*.csv", "local-temp-humidity"),
    ]:
        for path in sorted(data.glob(pattern))[:1]:
            with open(path, encoding="utf-8-sig") as f:
                reader = csv.reader(f)
                column = next(reader)[1]
                rows = (
                    [utc_seconds(datetime.strptime(r[0], "%Y-%m-%d %H:%M:%S")), r[1]]
                    for r in reader
                    if len(r) >= 2
                )
                write_csv(out / f"{name}.csv", ["time_s", column.lower()], rows)

    path = data / "daily-min-temperatures.txt"
    if path.exists():
        with open(path, encoding="utf-8-sig") as f:
            reader = csv.reader(f)
            next(reader)
            rows = (
                [utc_seconds(datetime.strptime(r[0], "%Y-%m-%d")), r[1]]
                for r in reader
                if len(r) >= 2
            )
            write_csv(out / "local-daily-min-temperatures.csv", ["time_s", "temp"], rows)


DATASETS = {
    "dwd": dwd_10min,
    "air-quality": uci_air_quality,
    "household-power": uci_household_power,
    "ecg": physionet_ecg,
    "elf": elf,
    "intel-lab": intel_lab,
    "nab": nab,
    "ampds2": ampds2,
    "pamap2": uci_pamap2,
    "local": local,
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "datasets", nargs="*", choices=[[]] + list(DATASETS), help="datasets (default: all)"
    )
    parser.add_argument("--out", type=Path, default=ROOT / "data", help="output directory")
    args = parser.parse_args()

    raw = args.out / "raw"
    args.out.mkdir(parents=True, exist_ok=True)
    failed = []
    for name in args.datasets or DATASETS:
        print(f"{name}:")
        try:
            DATASETS[name](args.out, raw)
        except Exception as e:  # noqa: BLE001 - continue with the other datasets
            print(f"  failed: {e}")
            failed.append(name)
    if failed:
        raise SystemExit(f"failed: {', '.join(failed)}")


if __name__ == "__main__":
    main()
