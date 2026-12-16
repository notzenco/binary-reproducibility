"""Smoke test the benchmark against the local release executable."""

import json
from pathlib import Path
import subprocess
import sys
import unittest


class Benchmark(unittest.TestCase):
    def test_cases_have_checked_outputs_and_measured_resources(self):
        command = [sys.executable, Path(__file__).with_name("benchmark.py"),
                   "--sizes", "1", "--runs", "2"]
        report = json.loads(subprocess.check_output(command))
        cases = {row["case"]: row for row in report["results"]}
        self.assertEqual(set(cases), {"identical", "one_byte", "fragmented", "shifted", "verify"})
        self.assertEqual(cases["fragmented"]["different_bytes"], 524288)
        self.assertEqual(cases["shifted"]["different_bytes"], 786521)
        self.assertEqual(cases["verify"]["input_bytes"], 4 * 1048576)
        for case in cases.values():
            self.assertEqual(len(case["elapsed_ns"]), 2)
            for key in ["peak_rss_bytes", "json_bytes", "median_ms", "mib_per_second"]:
                self.assertGreater(case[key], 0)
        self.assertNotIn(str(Path.home()), json.dumps(report))


if __name__ == "__main__":
    unittest.main()
