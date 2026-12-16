// Categories can overlap when a range touches different sections in A and B.
let visibleRanges;

function setupInvestigation() {
  el("findingLink").href = "#" + pair.id + "/finding";
  const coverage = el("attribution");
  if (pair.linker) {
    const e = report.linked_experiment;
    coverage.textContent = pair.id === "original" && e
      ? n(e.root_bytes)+" differing path bytes · "+n(e.unexplained_bytes)+" unexplained outside linker fields"
      : "File identity uses every byte, including linker fields.";
  } else if (pair.id === "impact" && pair.attribution) {
    const c = pair.attribution.totals;
    coverage.textContent = n(c.intact_move + c.shifted_match) + " explained by movement alone · " +
      n(c.unresolved) + " unresolved positions";
  } else {
    const confirmed = pair.finding.status !== "confirmed" ? 0 :
      pair.id === "original" ? report.experiment.root_bytes : pair.different_bytes;
    coverage.textContent = pair.different_bytes
      ? n(confirmed) + " confirmed · " + n(pair.different_bytes - confirmed) +
        " unexplained at file offsets" : "";
  }
  el("mapZoom").value = "file";
  const sections = new Map(pair.sections.map(s => [s.name,s.kind]));
  const headers = ["header / commands","ELF header","program headers","section headers"];
  const kind = s => sections.get(s.region) || (headers.includes(s.region) ? "metadata" : "other");
  const filters = el("rangeFilter");
  filters.replaceChildren();
  filters.hidden = !pair.sections.length;
  el("filterNote").hidden = filters.hidden ||
    !pair.ranges.some(r => r.left && r.right && kind(r.left) !== kind(r.right));
  for (const [key,title] of [["all","All ranges"],["code","Code"],["debug","Debug"],
                            ["metadata","Metadata"],["other","Other"]]) {
    const matches = key === "all" ? pair.ranges : pair.ranges.filter(r =>
      [r.left,r.right].some(s => s && kind(s) === key));
    const button = add(filters,"button",title + " ");
    add(button,"span",n(matches.length));
    button.value = key;
    button.onclick = () => {
      for (const b of filters.children) b.setAttribute("aria-pressed",b === button);
      visibleRanges = matches;
      const select = el("section");
      select.replaceChildren(new Option(key === "all" ? "All file offsets" : "All · " + title,""));
      for (const s of pair.sections) {
        if (key === "all" || s.kind === key) select.add(new Option(s.name + " · " + status(s),s.name));
      }
      select.disabled = select.options.length === 1;
      select.value = "";
      chooseSection();
    };
  }
  filters.firstChild.click();
}

function selectRange(range, zoom = false) {
  el("rangeFilter").firstChild.click();
  el("section").value = "";
  if (zoom) el("mapZoom").value = "range";
  chooseSection(range);
  el("range").focus();
}

function viewport(active) {
  const zoom = el("mapZoom");
  zoom.options[1].disabled = !section;
  zoom.options[2].disabled = !active;
  if (zoom.selectedOptions[0].disabled) zoom.value = "file";
  const size = Math.max(pair.left.size,pair.right.size);
  let start = 0, end = size;
  if (zoom.value === "section") {
    const bounds = [section.left,section.right].filter(Boolean);
    start = Math.min(...bounds.map(b => b.start));
    end = Math.max(...bounds.map(b => b.end));
  } else if (zoom.value === "range") {
    const r = active.left || active.right;
    const pad = Math.max(8,Math.ceil(width(active)/2));
    start = Math.max(0,r.start-pad);
    end = Math.min(size,r.end+pad);
  }
  el("mapWindow").textContent = span({start,end}) + " · " + bytes(end-start);
  return {start,end};
}

function showHex(active) {
  const preview = sides.map(([,side]) => active?.[side]?.preview?.split(" ") || []);
  const length = Math.max(...preview.map(p => p.length));
  el("hexInspector").hidden = !length;
  const rows = el("hexRows");
  rows.replaceChildren();
  el("hexValue").textContent = "";
  if (!length) return;
  const base = (active.left || active.right).start;
  el("hexCount").textContent = length + " of " + bytes(width(active)) + " · Arrow keys move the cursor";
  function highlight(index) {
    for (const button of rows.querySelectorAll("button")) {
      const selected = Number(button.dataset.index) === index;
      button.setAttribute("aria-pressed",selected);
      button.tabIndex = selected ? 0 : -1;
    }
    const offset = base+index;
    el("hexValue").textContent = "Offset " + n(offset) + " (0x" + offset.toString(16) + ")  ·  " +
      sides.map(([letter],i) => {
        const hex = preview[i][index];
        if (!hex) return letter + " EOF";
        const value = parseInt(hex,16);
        const ascii = value >= 32 && value <= 126 ? " ‘" + String.fromCharCode(value) + "’" : "";
        return letter + " " + hex + ascii;
      }).join("  ≠  ");
  }
  sides.forEach(([letter],i) => {
    const group = add(rows,"div");
    add(group,"span",letter,"tag");
    if (!preview[i].length) return add(group,"span","End of file","meta");
    const grid = add(group,"div",undefined,"octets");
    preview[i].forEach((hex,index) => {
      const button = add(grid,"button",hex);
      button.dataset.index = index;
      button.setAttribute("aria-label",letter + " at offset " + (base+index) + ", hex " + hex);
      button.onclick = () => highlight(index);
      button.onkeydown = event => {
        const target = {ArrowLeft:index-1,ArrowRight:index+1,ArrowUp:index-8,
                        ArrowDown:index+8,Home:0,End:length-1}[event.key];
        if (!Number.isInteger(target)) return;
        event.preventDefault();
        if (target < 0 || target >= length) return;
        highlight(target);
        grid.children[target].focus();
      };
    });
  });
  highlight(0);
}

// Links carry a build ID and numeric offsets or indices. They never contain
// file-derived strings. A stale link leaves the report usable.
function openLocation() {
  const match = /^#([a-z]+)\/(finding|range|aligned|field|layout|linker)(?:\/(\d{1,16}))?$/.exec(location.hash);
  if (!match) return false;
  const [,id,view,value] = match;
  const index = builds.findIndex(b => b.id === id);
  if (index < 0 || (view === "finding") !== (value === undefined)) return false;
  showBuild(index);
  const number = Number(value);
  let target;
  if (view === "range") {
    const range = pair.ranges.find(r => (r.left || r.right).start === number);
    if (!range) return false;
    selectRange(range,true);
    target = el("byteMap");
  } else if (view === "linker") {
    target = el("linkerEvidence");
    const button = el("linkerFields").children[number];
    if (target.hidden || !button) return false;
    button.click();
    button.focus();
  } else if (view === "finding") {
    target = document.querySelector(".hero");
  } else {
    const [panel,menu] = {aligned:["alignment","alignmentRange"],field:["evidence","field"],
                          layout:["layoutEffects","layoutSelection"]}[view];
    target = el(panel);
    const select = el(menu);
    if (target.hidden || (view === "field" && el("trace").hidden) || number >= select.options.length) return false;
    select.selectedIndex = number;
    select.onchange();
    select.focus();
  }
  target.scrollIntoView({block:"start"});
  return true;
}
