## Sensor and meter data

| Dataset | Ch. | Timestamps | Samples | Raw f32 | deflate 4 KiB | xz | LiTS | LiTS vs. raw |
|---|--:|---|--:|--:|--:|--:|--:|--:|
| ampds2-electricity | 11 | periodic | 500000 | 4.00 | 1.711 | 0.960 | 0.707 | 17.7% |
| ampds2-gas | 3 | periodic | 500000 | 4.00 | 0.176 | 0.083 | 0.122 | 3.0% |
| ampds2-water | 3 | periodic | 500000 | 4.00 | 0.299 | 0.156 | 0.335 | 8.4% |
| dwd-00433-10min | 4 | periodic | 79200 | 4.00 | 1.726 | 0.955 | 0.608 | 15.2% |
| intel-lab-mote31 * | 4 | irregular | 65694 | 5.00 | 2.043 | 1.376 | 3.911 | 78.2% |
| local-daily-min-temperatures | 1 | periodic | 3650 | 4.00 | 1.813 | 1.278 | 1.025 | 25.6% |
| local-electricity | 1 | periodic | 8511 | 4.06 | 0.275 | 0.168 | 0.193 | 4.8% |
| local-temp-humidity | 1 | periodic | 8511 | 4.06 | 0.627 | 0.396 | 0.413 | 10.2% |
| physionet-ecg-100 | 2 (vector) | periodic | 500000 | 4.00 | 1.159 | 0.620 | 0.601 | 15.0% |
| synth-ac-current | 1 | periodic | 100000 | 4.00 | 1.385 | 0.696 | 1.379 | 34.5% |
| synth-accelerometer | 3 (vector) | periodic | 100000 | 4.00 | 1.606 | 0.921 | 0.907 | 22.7% |
| synth-adc-noise | 1 | periodic | 100000 | 4.00 | 0.708 | 0.473 | 0.557 | 13.9% |
| synth-energy-counter | 1 | periodic | 100000 | 4.00 | 2.062 | 1.434 | 1.084 | 27.1% |
| synth-irregular-missing | 1 | irregular | 100000 | 8.00 | 4.222 | 3.094 | 2.688 | 33.6% |
| synth-steps | 1 | periodic | 100000 | 4.00 | 0.030 | 0.009 | 0.005 | 0.1% |
| synth-switch | 1 | periodic | 100000 | 4.00 | 0.046 | 0.025 | 0.028 | 0.7% |
| uci-air-quality | 13 | periodic | 9357 | 4.00 | 2.292 | 1.422 | 1.046 | 26.1% |
| uci-household-power | 7 | periodic | 500000 | 4.00 | 1.335 | 0.673 | 0.551 | 13.8% |
| uci-pamap2-101-acc-hand * | 3 (vector) | periodic | 376417 | 4.00 | 3.533 | 2.868 | 4.480 | 112.0% |
| uci-pamap2-101 | 4 | periodic | 376417 | 4.00 | 0.085 | 0.027 | 0.083 | 2.1% |

Median size of LiTS compared to raw: 15.1%

\* Values with more decimal places than the resolution of the measurement (used as published, rounding to the actual resolution would reduce the size of LiTS)

## Other benchmark datasets (Elf, NAB)

| Dataset | Ch. | Timestamps | Samples | Raw f32 | deflate 4 KiB | xz | LiTS | LiTS vs. raw |
|---|--:|---|--:|--:|--:|--:|--:|--:|
| elf-air-pressure | 1 | periodic | 100001 | 4.00 | 2.105 | 1.469 | 1.340 | 33.5% |
| elf-basel-temp * | 1 | periodic | 100001 | 4.00 | 2.727 | 1.590 | 4.613 | 115.3% |
| elf-basel-wind * | 1 | periodic | 100000 | 4.00 | 2.799 | 1.499 | 3.937 | 98.4% |
| elf-bird-migration | 1 | periodic | 89867 | 4.00 | 2.368 | 1.684 | 1.975 | 49.4% |
| elf-city-temp | 1 | periodic | 100001 | 4.00 | 1.396 | 0.900 | 0.950 | 23.8% |
| elf-dew-point-temp | 1 | periodic | 100001 | 4.00 | 2.299 | 1.449 | 1.156 | 28.9% |
| elf-ir-bio-temp | 1 | periodic | 100000 | 4.00 | 1.591 | 0.819 | 0.557 | 13.9% |
| elf-pm10-dust | 1 | periodic | 100002 | 4.00 | 0.855 | 0.501 | 0.580 | 14.5% |
| elf-stocks-de | 1 | periodic | 100002 | 4.00 | 1.564 | 0.989 | 1.014 | 25.3% |
| elf-stocks-uk | 1 | periodic | 100002 | 4.00 | 1.414 | 0.891 | 1.137 | 28.4% |
| elf-stocks-usa | 1 | periodic | 100002 | 4.00 | 1.394 | 0.897 | 0.690 | 17.2% |
| elf-wind-speed | 1 | periodic | 100000 | 4.00 | 1.283 | 0.731 | 0.761 | 19.0% |
| nab-ambient-temperature * | 1 | periodic | 7267 | 4.34 | 3.307 | 2.828 | 2.956 | 68.1% |
| nab-ec2-cpu | 1 | periodic | 4032 | 4.00 | 0.596 | 0.402 | 1.142 | 28.6% |
| nab-machine-temperature * | 1 | periodic | 22695 | 4.00 | 3.356 | 2.882 | 3.387 | 84.7% |
| nab-nyc-taxi | 1 | periodic | 10320 | 4.00 | 2.713 | 1.962 | 1.755 | 43.9% |
| nab-traffic-speed | 1 | irregular | 2500 | 8.00 | 3.991 | 2.694 | 1.855 | 23.2% |

Median size of LiTS compared to raw: 28.6%

\* Values with more decimal places than the resolution of the measurement (used as published, rounding to the actual resolution would reduce the size of LiTS)

## Block size and value format

Size of LiTS compared to scaled integers with 1 KiB blocks (median of all datasets): 256 B blocks 105.3%, 4 KiB blocks 98.8%, floats instead of scaled integers 225.1%.

| Dataset | 256 B | 1 KiB | 4 KiB | f32 (1 KiB) |
|---|--:|--:|--:|--:|
| ampds2-electricity | 0.747 | 0.707 | 0.697 | 2.087 |
| ampds2-gas | 0.128 | 0.122 | 0.120 | 0.210 |
| ampds2-water | 0.352 | 0.335 | 0.331 | 0.403 |
| dwd-00433-10min | 0.643 | 0.608 | 0.600 | 2.975 |
| elf-air-pressure | 1.410 | 1.340 | 1.322 | 2.545 |
| elf-basel-temp | 4.862 | 4.613 | 4.551 | 4.031 |
| elf-basel-wind | 4.156 | 3.937 | 3.890 | 4.157 |
| elf-bird-migration | 2.071 | 1.975 | 1.951 | 3.134 |
| elf-city-temp | 0.993 | 0.950 | 0.940 | 3.174 |
| elf-dew-point-temp | 1.215 | 1.156 | 1.142 | 3.630 |
| elf-ir-bio-temp | 0.583 | 0.557 | 0.551 | 3.092 |
| elf-pm10-dust | 0.605 | 0.580 | 0.574 | 2.132 |
| elf-stocks-de | 1.064 | 1.014 | 1.001 | 2.924 |
| elf-stocks-uk | 1.193 | 1.137 | 1.124 | 2.639 |
| elf-stocks-usa | 0.722 | 0.690 | 0.682 | 2.802 |
| elf-wind-speed | 0.794 | 0.761 | 0.753 | 3.987 |
| intel-lab-mote31 | 4.080 | 3.911 | 3.870 | 4.087 |
| local-daily-min-temperatures | 1.092 | 1.025 | 1.009 | 3.815 |
| local-electricity | 0.202 | 0.193 | 0.191 | 0.283 |
| local-temp-humidity | 0.435 | 0.413 | 0.406 | 1.811 |
| nab-ambient-temperature | 3.136 | 2.956 | 2.909 | 3.864 |
| nab-ec2-cpu | 1.197 | 1.142 | 1.129 | 3.432 |
| nab-machine-temperature | 3.611 | 3.387 | 3.336 | 3.882 |
| nab-nyc-taxi | 1.858 | 1.755 | 1.731 | 3.062 |
| nab-traffic-speed | 1.937 | 1.855 | 1.838 | 2.799 |
| physionet-ecg-100 | 0.640 | 0.601 | 0.592 | 2.243 |
| synth-ac-current | 1.481 | 1.379 | 1.367 | 3.104 |
| synth-accelerometer | 0.976 | 0.907 | 0.891 | 2.635 |
| synth-adc-noise | 0.588 | 0.557 | 0.549 | 1.969 |
| synth-energy-counter | 1.155 | 1.084 | 1.067 | 2.165 |
| synth-irregular-missing | 2.807 | 2.688 | 2.659 | 4.430 |
| synth-steps | 0.005 | 0.005 | 0.005 | 0.007 |
| synth-switch | 0.030 | 0.028 | 0.028 | 0.049 |
| uci-air-quality | 1.106 | 1.046 | 1.031 | 2.770 |
| uci-household-power | 0.581 | 0.551 | 0.544 | 1.737 |
| uci-pamap2-101-acc-hand | 4.840 | 4.480 | 4.395 | 4.138 |
| uci-pamap2-101 | 0.087 | 0.083 | 0.082 | 0.184 |

## Vector vs. separate time series

| Dataset | Ch. | Vector | Separate |
|---|--:|--:|--:|
| ampds2-electricity | 11 | 1.561 | 0.707 |
| ampds2-gas | 3 | 0.201 | 0.122 |
| ampds2-water | 3 | 0.328 | 0.335 |
| dwd-00433-10min | 4 | 0.770 | 0.608 |
| intel-lab-mote31 | 4 | 2.524 | 3.911 |
| physionet-ecg-100 | 2 | 0.601 | 0.600 |
| synth-accelerometer | 3 | 0.907 | 0.892 |
| uci-air-quality | 13 | 2.663 | 1.046 |
| uci-household-power | 7 | 1.018 | 0.551 |
| uci-pamap2-101-acc-hand | 3 | 4.480 | 4.301 |
| uci-pamap2-101 | 4 | 0.130 | 0.083 |
