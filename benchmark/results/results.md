## Sensor and meter data

| Dataset | Ch. | Timestamps | Samples | Raw f32 | deflate 4 KiB | xz | LiTS | LiTS vs. raw |
|---|--:|---|--:|--:|--:|--:|--:|--:|
| ampds2-electricity | 11 | periodic | 500000 | 4.00 | 1.711 | 0.960 | 0.707 | 17.7% |
| ampds2-gas | 3 | periodic | 500000 | 4.00 | 0.176 | 0.083 | 0.122 | 3.0% |
| ampds2-water | 3 | periodic | 500000 | 4.00 | 0.299 | 0.156 | 0.335 | 8.4% |
| dwd-00433-10min | 4 | periodic | 79200 | 4.00 | 1.726 | 0.955 | 0.609 | 15.2% |
| intel-lab-mote31 * | 4 | irregular | 65694 | 5.00 | 2.043 | 1.376 | 3.913 | 78.3% |
| local-daily-min-temperatures | 1 | periodic | 3650 | 4.00 | 1.813 | 1.278 | 1.023 | 25.6% |
| local-electricity | 1 | periodic | 8511 | 4.06 | 0.275 | 0.168 | 0.193 | 4.8% |
| local-temp-humidity | 1 | periodic | 8511 | 4.06 | 0.627 | 0.396 | 0.413 | 10.2% |
| physionet-ecg-100 | 2 (vector) | periodic | 500000 | 4.00 | 1.159 | 0.620 | 0.602 | 15.0% |
| synth-ac-current | 1 | periodic | 100000 | 4.00 | 1.385 | 0.696 | 1.356 | 33.9% |
| synth-accelerometer | 3 (vector) | periodic | 100000 | 4.00 | 1.606 | 0.921 | 0.908 | 22.7% |
| synth-adc-noise | 1 | periodic | 100000 | 4.00 | 0.708 | 0.473 | 0.557 | 13.9% |
| synth-energy-counter | 1 | periodic | 100000 | 4.00 | 2.062 | 1.434 | 1.085 | 27.1% |
| synth-irregular-missing | 1 | irregular | 100000 | 8.00 | 4.222 | 3.094 | 2.689 | 33.6% |
| synth-steps | 1 | periodic | 100000 | 4.00 | 0.030 | 0.009 | 0.005 | 0.1% |
| synth-switch | 1 | periodic | 100000 | 4.00 | 0.046 | 0.025 | 0.028 | 0.7% |
| uci-air-quality | 13 | periodic | 9357 | 4.00 | 2.292 | 1.422 | 1.046 | 26.1% |
| uci-household-power | 7 | periodic | 500000 | 4.00 | 1.335 | 0.673 | 0.551 | 13.8% |
| uci-pamap2-101-acc-hand * | 3 (vector) | periodic | 376417 | 4.00 | 3.533 | 2.868 | 4.483 | 112.1% |
| uci-pamap2-101 | 4 | periodic | 376417 | 4.00 | 0.085 | 0.027 | 0.083 | 2.1% |

Median size of LiTS compared to raw: 15.1%

\* Values with more decimal places than the resolution of the measurement (used as published, rounding to the actual resolution would reduce the size of LiTS)

## Other benchmark datasets (Elf, NAB)

| Dataset | Ch. | Timestamps | Samples | Raw f32 | deflate 4 KiB | xz | LiTS | LiTS vs. raw |
|---|--:|---|--:|--:|--:|--:|--:|--:|
| elf-air-pressure | 1 | periodic | 100001 | 4.00 | 2.105 | 1.469 | 1.340 | 33.5% |
| elf-basel-temp * | 1 | periodic | 100001 | 4.00 | 2.727 | 1.590 | 4.613 | 115.3% |
| elf-basel-wind * | 1 | periodic | 100000 | 4.00 | 2.799 | 1.499 | 3.941 | 98.5% |
| elf-bird-migration | 1 | periodic | 89867 | 4.00 | 2.368 | 1.684 | 1.975 | 49.4% |
| elf-city-temp | 1 | periodic | 100001 | 4.00 | 1.396 | 0.900 | 0.951 | 23.8% |
| elf-dew-point-temp | 1 | periodic | 100001 | 4.00 | 2.299 | 1.449 | 1.157 | 28.9% |
| elf-ir-bio-temp | 1 | periodic | 100000 | 4.00 | 1.591 | 0.819 | 0.557 | 13.9% |
| elf-pm10-dust | 1 | periodic | 100002 | 4.00 | 0.855 | 0.501 | 0.581 | 14.5% |
| elf-stocks-de | 1 | periodic | 100002 | 4.00 | 1.564 | 0.989 | 1.014 | 25.4% |
| elf-stocks-uk | 1 | periodic | 100002 | 4.00 | 1.414 | 0.891 | 1.138 | 28.4% |
| elf-stocks-usa | 1 | periodic | 100002 | 4.00 | 1.394 | 0.897 | 0.690 | 17.3% |
| elf-wind-speed | 1 | periodic | 100000 | 4.00 | 1.283 | 0.731 | 0.762 | 19.0% |
| nab-ambient-temperature * | 1 | periodic | 7267 | 4.34 | 3.307 | 2.828 | 2.957 | 68.1% |
| nab-ec2-cpu | 1 | periodic | 4032 | 4.00 | 0.596 | 0.402 | 1.140 | 28.5% |
| nab-machine-temperature * | 1 | periodic | 22695 | 4.00 | 3.356 | 2.882 | 3.388 | 84.7% |
| nab-nyc-taxi | 1 | periodic | 10320 | 4.00 | 2.713 | 1.962 | 1.756 | 43.9% |
| nab-traffic-speed | 1 | irregular | 2500 | 8.00 | 3.991 | 2.694 | 1.855 | 23.2% |

Median size of LiTS compared to raw: 28.5%

\* Values with more decimal places than the resolution of the measurement (used as published, rounding to the actual resolution would reduce the size of LiTS)

## Block size and value format

Size of LiTS compared to scaled integers with 1 KiB blocks (median of all datasets): 256 B blocks 106.4%, 4 KiB blocks 98.7%, floats instead of scaled integers 229.0%.

| Dataset | 256 B | 1 KiB | 4 KiB | f32 (1 KiB) |
|---|--:|--:|--:|--:|
| ampds2-electricity | 0.754 | 0.707 | 0.697 | 2.089 |
| ampds2-gas | 0.129 | 0.122 | 0.120 | 0.210 |
| ampds2-water | 0.355 | 0.335 | 0.331 | 0.403 |
| dwd-00433-10min | 0.649 | 0.609 | 0.600 | 2.977 |
| elf-air-pressure | 1.423 | 1.340 | 1.323 | 2.547 |
| elf-basel-temp | 4.945 | 4.613 | 4.549 | 4.032 |
| elf-basel-wind | 4.205 | 3.941 | 3.891 | 4.159 |
| elf-bird-migration | 2.087 | 1.975 | 1.952 | 3.136 |
| elf-city-temp | 1.001 | 0.951 | 0.941 | 3.175 |
| elf-dew-point-temp | 1.225 | 1.157 | 1.143 | 3.631 |
| elf-ir-bio-temp | 0.587 | 0.557 | 0.551 | 3.094 |
| elf-pm10-dust | 0.610 | 0.581 | 0.574 | 2.134 |
| elf-stocks-de | 1.073 | 1.014 | 1.002 | 2.925 |
| elf-stocks-uk | 1.203 | 1.138 | 1.124 | 2.640 |
| elf-stocks-usa | 0.728 | 0.690 | 0.682 | 2.804 |
| elf-wind-speed | 0.800 | 0.762 | 0.753 | 3.989 |
| intel-lab-mote31 | 4.111 | 3.913 | 3.871 | 4.089 |
| local-daily-min-temperatures | 1.099 | 1.023 | 1.009 | 3.813 |
| local-electricity | 0.206 | 0.193 | 0.191 | 0.283 |
| local-temp-humidity | 0.439 | 0.413 | 0.406 | 1.816 |
| nab-ambient-temperature | 3.198 | 2.957 | 2.909 | 3.864 |
| nab-ec2-cpu | 1.216 | 1.140 | 1.128 | 3.438 |
| nab-machine-temperature | 3.645 | 3.388 | 3.335 | 3.883 |
| nab-nyc-taxi | 1.879 | 1.756 | 1.731 | 3.063 |
| nab-traffic-speed | 1.941 | 1.855 | 1.838 | 2.796 |
| physionet-ecg-100 | 0.650 | 0.602 | 0.592 | 2.244 |
| synth-ac-current | 1.515 | 1.356 | 1.357 | 3.106 |
| synth-accelerometer | 0.997 | 0.908 | 0.891 | 2.637 |
| synth-adc-noise | 0.594 | 0.557 | 0.549 | 1.969 |
| synth-energy-counter | 1.168 | 1.085 | 1.067 | 2.166 |
| synth-irregular-missing | 2.828 | 2.689 | 2.659 | 4.432 |
| synth-steps | 0.005 | 0.005 | 0.005 | 0.007 |
| synth-switch | 0.030 | 0.028 | 0.028 | 0.049 |
| uci-air-quality | 1.118 | 1.046 | 1.030 | 2.771 |
| uci-household-power | 0.587 | 0.551 | 0.544 | 1.739 |
| uci-pamap2-101-acc-hand | 4.967 | 4.483 | 4.396 | 4.140 |
| uci-pamap2-101 | 0.088 | 0.083 | 0.082 | 0.184 |

## Vector vs. separate time series

| Dataset | Ch. | Vector | Separate |
|---|--:|--:|--:|
| ampds2-electricity | 11 | 1.569 | 0.707 |
| ampds2-gas | 3 | 0.201 | 0.122 |
| ampds2-water | 3 | 0.329 | 0.335 |
| dwd-00433-10min | 4 | 0.771 | 0.609 |
| intel-lab-mote31 | 4 | 2.529 | 3.913 |
| physionet-ecg-100 | 2 | 0.602 | 0.601 |
| synth-accelerometer | 3 | 0.908 | 0.893 |
| uci-air-quality | 13 | 2.672 | 1.046 |
| uci-household-power | 7 | 1.021 | 0.551 |
| uci-pamap2-101-acc-hand | 3 | 4.483 | 4.303 |
| uci-pamap2-101 | 4 | 0.130 | 0.083 |
