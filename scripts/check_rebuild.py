"""Check the controlled demo and write the successful verification to stdout."""
import argparse
from hashlib import sha256
from itertools import zip_longest
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory


def check(tool, target):
    def run(*args, expected=0):
        result = subprocess.run([tool, *args], stdout=subprocess.PIPE)
        if result.returncode != expected:
            raise RuntimeError(f"{args[0]} exited {result.returncode}, expected {expected}")
        return result.stdout

    with TemporaryDirectory(prefix="bytewhy-check-") as temp:
        root = Path(temp) / "demo"
        run("demo", *target, root)
        report = json.loads((root / "report.json").read_bytes())
        before = [root / side / "original.o" for side in ("alpha", "bravo")]
        after = [root / side / "mapped.o" for side in ("alpha", "bravo")]
        changed = root / "bravo" / "changed.o"
        experiment = report["experiment"]
        original, mapped, control = report["comparisons"]
        if (original["finding"]["status"] != "confirmed" or experiment["root_bytes"] != 5
                or experiment["unexplained_bytes"] or not mapped["identical"]
                or control["identical"] or control["dwarf"]["text_identical"] is not False):
            raise RuntimeError("fixture controls failed")
        for pair, paths in [(original, before), (mapped, after), (control, [after[1], changed]),
                            (experiment["mapping_effect"], [before[0], after[0]])]:
            left, right = (p.read_bytes() for p in paths)
            for side, data in [("left", left), ("right", right)]:
                if sha256(data).hexdigest() != pair[side]["sha256"]:
                    raise RuntimeError("digest mismatch")
            count = sum(a != b for a, b in zip_longest(left, right))
            if count != pair["different_bytes"] or (left == right) != pair["identical"]:
                raise RuntimeError("positional comparison mismatch")
        gate = ["verify", "--require-unchanged-code", "--before", *before, "--after"]
        summary = run(*gate, *after, "--markdown")
        # Matching edited outputs must still fail the strict check.
        failure = json.loads(run(*gate, changed, changed, "--json", expected=1))
        if (not failure["comparisons"][1]["identical"]
                or failure["verification"]["code_gate"] != "changed"):
            raise RuntimeError("code check missed the source change")
        if b"Code gate **passed**" not in summary or str(root).encode() in summary:
            raise RuntimeError("invalid job summary")
        return summary.decode("utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tool", type=Path)
    parser.add_argument("--target")
    args = parser.parse_args()
    print(check(args.tool.resolve(), ["--target", args.target] if args.target else []), end="")
