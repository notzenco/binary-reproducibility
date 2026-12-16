"""Exercise self-contained reports in a disposable, headless Chromium profile."""
import argparse
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory


def render(root, browser, document, checks, fragment="", width=375):
    script = """<script>
    (() => {
      const get = id => document.getElementById(id);
      const check = (value, reason) => { if (!value) throw Error(reason); };
      const change = (id, value) => {
        get(id).value = value;
        get(id).dispatchEvent(new Event('change'));
      };
      try {
    """ + checks + """
        check(document.documentElement.scrollWidth <= innerWidth, 'horizontal overflow');
        document.body.textContent = 'PASS';
      } catch (error) { document.body.textContent = 'FAIL ' + error.message; }
    })();
    </script>"""
    page = root / "check.html"
    page.write_text(document.replace("</body>", script + "</body>"), encoding="utf-8")
    result = subprocess.run([
        browser, "--headless", "--user-data-dir=" + str(root / "browser"),
        "--disable-background-networking", "--no-first-run", "--no-default-browser-check",
        "--host-resolver-rules=MAP * ~NOTFOUND", f"--window-size={width},950",
        "--dump-dom", page.as_uri() + fragment,
    ], check=True, capture_output=True, text=True, timeout=30)
    if "<body>PASS" not in result.stdout:
        raise RuntimeError(result.stdout.partition("<body>")[2][:140] or "No test result")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tool", type=Path)
    parser.add_argument("--browser", default="google-chrome")
    parser.add_argument("--target")
    args = parser.parse_args()
    tool = args.tool.resolve()
    with TemporaryDirectory(prefix="bytewhy-ui-") as tmp:
        root = Path(tmp)
        demo = root / "experiment"
        target = ["--target", args.target] if args.target else []
        subprocess.run([tool, "demo", *target, demo], check=True, stdout=subprocess.DEVNULL)
        html = (demo / "report.html").read_text(encoding="utf-8")
        render(root, args.browser, html, """
          check(get('attribution').textContent.includes('5 confirmed'), 'root coverage');
          check(get('hexInspector').hidden, 'private preview');
          check(get('rangeLink').hash.startsWith('#original/range/'), 'range permalink');
          change('mapZoom', 'range');
          check(get('mapWindow').textContent.includes('['), 'zoom window');
          get('rangeFilter').querySelector('[value=code]').click();
          check(get('range').disabled, 'original code unchanged');
          document.querySelectorAll('#steps button')[2].click();
          get('rangeFilter').querySelector('[value=code]').click();
          check(!get('range').disabled && get('status').textContent.includes('Selected'), 'code control');
        """, width=320)
        render(root, args.browser, html, """
          check(get('stage').textContent.includes('Same root'), 'build link');
          check(get('referenceFlow').querySelector('button'), 'reference graph');
          get('referenceFlow').querySelector('button').click();
          check(get('fieldLink').hash.startsWith('#impact/field/'), 'field link');
          check(get('links').textContent.includes('debug_info'), 'field trace');
          check(get('alignmentLink').hash.startsWith('#impact/aligned/'), 'alignment link');
          get('inspectField').click();
          check(!get('range').disabled && get('mapZoom').value === 'range', 'follow field');
        """, "#impact/field/0", 1176)

        for width in (320, 1176):
            render(root, args.browser, html, """
              check(!get('layoutEffects').hidden, 'layout view');
              const kinds = get('layoutLegend');
              const pick = key => kinds.querySelector('[value=' + key + ']').click();
              pick('intact_move');
              check(get('layoutProof').textContent.includes(' = '), 'both peer matches');
              check(get('layoutLink').hash.startsWith('#impact/layout/'), 'layout link');
              pick('moved_reference');
              check(get('layoutProof').textContent.includes('→'), 'encoded offset evidence');
              pick('unresolved');
              check(get('layoutProof').textContent.includes('End of file'), 'unresolved split');
              pick('string_table');
              get('layoutInspect').click();
              check(get('mapZoom').value === 'range', 'zoom to evidence');
              document.querySelectorAll('#steps button')[1].click();
              check(get('layoutEffects').hidden, 'no stale evidence after selection');
            """, "#impact/layout/0", width)
        render(root, args.browser, html, """
          check(get('layoutSelection').selectedIndex === 1, 'restore layout selection');
          check(get('layoutLink').hash === '#impact/layout/1', 'restore proof link');
        """, "#impact/layout/1")
        render(root, args.browser, html, r"""
          const data = JSON.parse(get('report').textContent).experiment.mapping_effect;
          const select = get('layoutSelection');
          let checked = false;
          for (let i=0; i<select.options.length; i++) {
            change('layoutSelection', String(i));
            const match = get('layoutProof').textContent.match(/A\[(\d+)\] ≠/);
            if (!match) continue;
            const offset = Number(match[1]);
            if (data.ranges.some(r => (r.left||r.right).start <= offset && offset < (r.left||r.right).end)) continue;
            check(!get('layoutInspect').disabled, 'omitted sample navigation');
            get('layoutInspect').click();
            check(get('range').selectedOptions[0].text.includes('Sample'), 'sample label');
            check(get('hint').textContent.includes('omitted'), 'sample limitation');
            check(get('sides').textContent.includes('[' + offset + ', ' + (offset+1) + ')'), 'exact sample offset');
            check(get('rangeLink').hidden && get('hexInspector').hidden, 'no invented range or bytes');
            check(get('map').querySelectorAll('.active').length === 2, 'both sample markers');
            checked = true;
            break;
          }
          check(checked, 'expected an omitted positional sample in this fixture');
        """, "#impact/layout/0")
        linked = root / "linked"
        subprocess.run([tool, "demo", "--linked", *target, linked], check=True, stdout=subprocess.DEVNULL)
        linked_html = (linked / "report.html").read_text(encoding="utf-8")
        for width in (320, 1176):
            render(root, args.browser, linked_html, """
              check(!get('linkerEvidence').hidden, 'linked evidence');
              const fields = get('linkerFields').querySelectorAll('button');
              check(fields[0].textContent.includes('changed'), 'changed identifier');
              check(get('linkerCode').textContent.includes('unchanged'), 'original code');
              check(get('linkerLink').hash === '#original/linker/0', 'identifier link');
              check(get('linkerDetail').textContent.includes('SHA-256'), 'payload fingerprints');
              get('linkerInspect').click();
              check(get('mapZoom').value === 'range', 'identifier zoom');
              fields[fields.length-1].click();
              check(get('linkerDetail').textContent.includes('file!()'), 'controlled source path');
              get('linkerInspect').click();
              check(get('sides').textContent.includes('['), 'locate path');
              const steps = document.querySelectorAll('#steps button');
              steps[1].click();
              check(get('linkerFields').textContent.includes('equal'), 'matching identifier');
              check(get('linkerInspect').disabled, 'no stale inspection control');
              steps[2].click();
              check(get('linkerCode').textContent.includes('changed'), 'edited code');
              check(get('inputs').textContent.includes('/src/build'), 'controlled prefix');
              check(get('hexInspector').hidden, 'default redaction');
            """, "#original/linker/0", width)
        render(root, args.browser, linked_html, """
          check(get('linkerLink').hash === '#original/linker/1', 'restore linker evidence');
          check(get('linkerFields').children[1].getAttribute('aria-pressed') === 'true', 'selected field');
        """, "#original/linker/1")
        (root / "a").write_bytes(b"start" + bytes(range(20)))
        (root / "b").write_bytes(b"start" + b"Z" * 21)
        pair = subprocess.run([tool, "--html", "--bytes", root / "a", root / "b"],
                              capture_output=True, text=True)
        if pair.returncode != 1:
            raise RuntimeError("expected differing files")
        render(root, args.browser, pair.stdout, """
          const cells = get('hexInspector').querySelectorAll('button[data-index]');
          check(cells.length === 32, 'preview cap');
          cells[3].click();
          check(get('hexInspector').querySelectorAll('[aria-pressed=true]').length === 2, 'paired cursor');
          check(get('hexValue').textContent.includes('0x8'), 'absolute byte offset');
          check(get('hexValue').textContent.includes('03') && get('hexValue').textContent.includes('5a'), 'byte values');
          get('next').click();
          check(get('hexValue').textContent.includes('EOF'), 'short input');
        """, "#pair/range/5", 320)
        render(root, args.browser, pair.stdout, """
          check(get('range').selectedIndex === 1, 'restore second range');
          check(get('hexValue').textContent.includes('EOF'), 'restore short side');
        """, "#pair/range/25")
        render(root, args.browser, pair.stdout, """
          check(get('range').selectedIndex === 0, 'invalid fragment fallback');
        """, "#pair/range/999999")
    print("Offline report checks passed")


if __name__ == "__main__":
    main()
