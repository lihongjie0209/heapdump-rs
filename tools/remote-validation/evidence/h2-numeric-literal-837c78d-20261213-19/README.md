# Lazy exact numeric literal cache A/B

Frozen010383b vs837c78d, home-ubuntu CPU0/1, AB/BA/AB six new processes. Same immutable17GB database from9.974GB H2 dump, full6266176-row class scan/exact MAX address-value projection and complete data match. Whole DB SHA before each query and after all seven match. All samples retained; no import/MAT run or historical pooling.

Medians wall3.59→2.99s(-16.71%),user2.60→1.98s(-23.85%),sys0.97→1.00,RSS11040→11484KiB. All three paired wall/user improved. Cache retains exact numeric types and lazy short-circuit behavior, accounted against retained-memory budget. Does not cache object data or change index/scan/precision. n3/SHA-warm/shared host limits apply.

raw/ contains exact remote outputs, GNU time, observed time, command/env, memory/binary/database identity and status. runner.py is run-at-start source; remote-sha256.json independently verifies each raw file. Root runner24353 and capacity controller36507 exit0. See [full report](../../../../docs/NUMERIC_LITERAL_OPTIMIZATION_REPORT.md).
