"use strict";
const el = id => document.getElementById(id);
const report = JSON.parse(el("report").textContent);
const builds = report.comparisons.slice();
if (report.experiment?.mapping_effect) builds.push(report.experiment.mapping_effect);
const counts = new Intl.NumberFormat("en-US");
const n = value => counts.format(value);
const bytes = x => n(x) + (x === 1 ? " byte" : " bytes");
const differs = x => bytes(x) + (x === 1 ? " differs" : " differ");
const span = r => r ? "[" + r.start + ", " + r.end + ")" : "absent";
const width = r => (r.left || r.right).end - (r.left || r.right).start;
const bySize = (a, b) => width(b) - width(a);
const names = {before:"Before",after:"After",original:"Original", mapped:"Mapped", control:"Control", impact:"Mapping effect", pair:"File comparison"};
const descriptions = {before:"Before rebuild",after:"After rebuild",original:"Different roots", mapped:"Same path mapping", control:"Source change", impact:"Same root · Original vs mapped", pair:"Original bytes"};
const fileLabels = {before:["A · original","B · original"],after:["A · rebuilt","B · rebuilt"],original:["Alpha","Bravo"], mapped:["Alpha · mapped","Bravo · mapped"],
                    impact:["Alpha · original","Alpha · mapped"], control:["Bravo · mapped","Bravo · edited"], pair:["Left input","Right input"]};
const sides = [["A","left"],["B","right"]];
const status = s => s.status.replaceAll("_"," ");
let pair, ranges, section;

function add(parent, tag, text, cls) {
  const item = document.createElement(tag);
  if (text !== undefined) item.textContent = text;
  if (cls) item.className = cls;
  parent.append(item);
  return item;
}

function showBuild(index) {
  pair = builds[index];
  Array.from(el("steps").children).forEach((btn, i) => btn.setAttribute("aria-pressed", i === index));
  el("stage").textContent = descriptions[pair.id] + "   /   " + pair.left.format +
      (pair.left.format !== pair.right.format ? " + " + pair.right.format : "");
  el("verdict").textContent = pair.identical ? "Byte-identical" : differs(pair.different_bytes);
  el("verdict").classList.toggle("same",pair.identical);
  const largest = pair.ranges.slice().sort(bySize)[0];
  const lead = el("lead");
  lead.replaceChildren();
  if (largest) {
    const regions = [...new Set([largest.left?.region, largest.right?.region].filter(Boolean))];
    lead.append(pair.range_count === 1 ? "One range in " : "Largest of " + n(pair.range_count) + " ranges · " + bytes(width(largest)) + " in ");
    add(lead,"code",regions.join(" ↔ "));
  } else {
    lead.textContent = bytes(pair.left.size) + " compared · 0 differing ranges";
  }
  el("confidence").textContent = pair.finding.status;
  el("confidence").className = pair.finding.status;
  el("explanation").textContent = pair.finding.explanation;
  const warnings = [...new Set([pair.left.warning,pair.right.warning].filter(Boolean))];
  for (const note of pair.dwarf?.warnings || []) warnings.push("Partial analysis · " + note);
  showLinker(pair.linker,warnings);
  showEvidence(pair.dwarf);
  showLayout(pair.attribution);
  showAlignment(pair.alignment);
  if (pair.alignment?.warning) warnings.push(pair.alignment.warning + " Unresolved bytes remain in the raw comparison.");
  if (pair.omitted_ranges) warnings.push(n(pair.omitted_ranges) + " ranges omitted. Counts cover all bytes. The map shows retained ranges and any selected sample.");
  el("warnings").hidden = !warnings.length;
  el("warnings").textContent = warnings.join(" ");
  const files = el("files");
  files.replaceChildren();
  sides.forEach(([letter,side],i) => {
    const file = pair[side];
    const row = add(files,"div",undefined,"file");
    add(row,"span",letter,"tag");
    const info = add(row,"div");
    add(info,"b",fileLabels[pair.id][i]);
    info.append(bytes(file.size) + " · " + file.format);
    if (file.path) add(info,"div", file.path);
    add(row,"code",file.sha256);
  });

  setupInvestigation();
  const initial = pair.sections.find(s => s.name === largest?.left?.region || s.name === largest?.right?.region);
  if (initial) {
    el("section").value = initial.name;
    chooseSection(largest);
  }
}

function chooseSection(preferred) {
  section = pair.sections.find(s => s.name === el("section").value);
  ranges = visibleRanges.filter(r => !section || r.left?.region === section.name || r.right?.region === section.name);
  const select = el("range");
  select.replaceChildren();
  const best = preferred || ranges.slice().sort(bySize)[0];
  ranges.forEach((r, i) => select.add(new Option((i+1) + "/" + ranges.length + "  " + span(r.left || r.right), String(i))));
  if (preferred?.sample) {
    select.add(new Option("Sample · offset " + preferred.left.start,String(ranges.length)));
    ranges.push(preferred);
  }
  if (!ranges.length) select.add(new Option(pair.omitted_ranges ? "No retained range" : "No differences","0"));
  select.disabled = !ranges.length;
  select.selectedIndex = Math.max(0,ranges.indexOf(best));
  inspect();
}

function inspect() {
  const index = el("range").selectedIndex;
  const active = ranges[index];
  el("prev").disabled = index <= 0;
  el("next").disabled = index + 1 >= ranges.length;
  el("status").textContent = active?.sample ? "Evidence · One sampled mismatch" : section
    ? "Section " + status(section) + " · " + differs(section.different_bytes) + " by section offset" +
      (section.first_change === null ? "" : " · First difference at +" + section.first_change)
    : active ? "Selected range · " + bytes(width(active)) +
      (!active.left ? " beyond the end of A" : !active.right ? " beyond the end of B" : " at matching file offsets") :
      pair.identical ? "All original bytes match." : "No retained differences here.";
  const container = el("sides");
  container.replaceChildren();
  sides.forEach(([letter,side],i) => {
    const card = add(container,"div",undefined,"side");
    const title = add(card,"div",undefined,"side-title");
    add(title,"span",letter,"tag");
    const hit = active?.[side];
    title.append(hit?.region || (active ? "End of file" : section?.name || fileLabels[pair.id][i]));
    const bounds = section ? section[side] : {start:0,end:pair[side].size};
    add(card,"p",active ? span(hit) : span(bounds),"address");
    let note = (section ? "Section " : "File ") + span(bounds);
    if (section && bounds && section.first_change !== null) {
      const at = bounds.start + section.first_change;
      note += at < bounds.end ? " · First change at " + at : " · End of section";
    }
    if (!active && bounds) note = bytes(bounds.end-bounds.start) + (section ? " in section" : " in file");
    add(card,"p",note,"meta");

  });
  el("hint").textContent = active?.sample
    ? "The containing range was omitted. Only this position is marked. No byte preview is available."
    : (pair.sections.length ? "Stripes mark bytes outside sections. " : "") +
    (active && !(active.left?.preview || active.right?.preview) ? "Byte previews withheld. Use --bytes to include them." :
    "The tracks share a common file offset scale.");
  showHex(active);
  el("rangeLink").hidden = !active || !!active.sample;
  if (active && !active.sample) el("rangeLink").href = "#" + pair.id + "/range/" + (active.left || active.right).start;
  drawMap(active);
}

function drawMap(active) {
  const map = el("map");
  map.replaceChildren();
  const view = viewport(active);
  const scale = 100 / Math.max(1,view.end-view.start);
  sides.forEach(([letter,side]) => {
    const lane = add(map,"div",undefined,"lane");
    add(lane,"span",letter);
    const track = add(lane,"div",undefined,"track");
    function mark(bounds,cls,title,action) {
      if (!bounds) return;
      const start = Math.max(bounds.start,view.start);
      const end = Math.min(bounds.end,view.end);
      if (start >= end) return;
      const item = add(track,"div",undefined,cls);
      item.style.left = "min(" + (start-view.start)*scale + "%, calc(100% - 4px))";
      item.style.width = (end-start)*scale + "%";
      item.title = title + " " + span(bounds);
      if (action) item.onclick = action;
    }
    mark({start:0,end:pair[side].size},"base","File");
    for (const s of pair.sections) {
      mark(s[side],s===section?"chosen":"match",s.name,() => {
        if (![...el("section").options].some(o => o.value === s.name)) el("rangeFilter").firstChild.click();
        el("section").value = s.name;
        chooseSection();
      });
    }
    for (const r of visibleRanges) {
      mark(r[side],r===active?"delta active":"delta","Different",() => {
        el("section").value = [...el("section").options].find(o=>o.value===r[side].region)?.value || "";
        chooseSection(r);
      });
    }
    if (active?.sample) mark(active[side],"delta active","Sampled mismatch");
    add(lane,"span",n(pair[side].size)+" B","size");
  });
}

el("kind").textContent = report.verification ? "Rebuild verification" : report.linked_experiment ? "Linked executable experiment" : report.experiment ? "Rebuild experiment" : "Binary comparison";
el("version").textContent = "v" + report.tool_version + " · Offline report";
el("section").onchange = () => chooseSection();
el("range").onchange = inspect;
el("mapZoom").onchange = () => drawMap(ranges[el("range").selectedIndex]);
for (const [id,delta] of [["prev",-1],["next",1]]) {
  el(id).onclick = () => {
    el("range").selectedIndex += delta;
    inspect();
    if (el(id).disabled) el("range").focus();
  };
}
el("steps").hidden = builds.length === 1;
builds.forEach((c,index) => {
  const button = add(el("steps"),"button",undefined,"step");
  const title = add(button,"div");
  add(title,"b",names[c.id]);
  add(title,"span",c.identical ? "Identical" : bytes(c.different_bytes) + " changed");
  add(button,"div",c.identical ? "=" : "≠","symbol").setAttribute("aria-hidden","true");
  button.onclick = () => showBuild(index);
});

const e = report.experiment || report.linked_experiment;
el("experiment").hidden = !e;
if (e) {
  const show = (key,value) => {
    add(el("inputs"),"dt",key);
    add(el("inputs"),"dd",value);
  };
  if (report.linked_experiment) {
    show("Link driver",e.driver);
    show("Original mapping",e.original_mapping);
    show("Embedded file!()","/src/alpha/linked.rs and /src/bravo/linked.rs at "+span(e.original_path));
    show("Mapped file!()","/src/build/linked.rs at "+span(e.mapped_path));
    show("Attribution",bytes(e.root_bytes)+" in the path. "+bytes(e.unexplained_bytes)+" unexplained outside linker fields.");
  } else {
    show("Original roots","alpha and bravo · full root strings in both objects at " + (e.root_matches.map(span).join(", ") || "no shared offset"));
    show("Mapped roots","/build in both objects at " + (e.mapped_matches.map(span).join(", ") || "no shared offset"));
    show("Attribution",bytes(e.root_bytes)+" overlap the roots. "+bytes(e.unexplained_bytes)+" unexplained in the original pair.");
  }
  show("Compiler",e.compiler);
  show("Command","rustc "+e.flags.join(" ")+(report.linked_experiment ? " "+e.original_mapping+" -o meter <root>/linked.rs" : " -o meter.o fixture.rs"));
  show("Rebuild flag",e.mapping);
  show("Control",e.change);
  show("Source SHA-256",e.source_sha256);
  show("Edited SHA-256",e.changed_source_sha256);
}
if (report.verification) showVerification(report.verification);
function restoreLocation() {
  if (!openLocation()) showBuild(report.verification ? 1 : 0);
}
window.addEventListener("hashchange",restoreLocation);
restoreLocation();

function showVerification(v) {
  el("verification").hidden = false;
  if (v.code_gate) {
    const passed = v.code_gate === "passed";
    el("codeGate").hidden = false;
    el("codeGate").className = passed ? "ok hint" : "warning";
    el("codeGate").textContent = "Code gate · " + v.code_gate +
      (passed ? " — Executable sections matched on both sides." :
        " — Verification requires unchanged executable sections on both sides.");
  }
  document.querySelector(".hero").before(el("steps"));
  el("outcome").textContent = {
    identical:"Both pairs match internally", resolved:"Rebuilt files match",
    still_different:"Rebuilt files still differ", regressed:"New differences after rebuild"
  }[v.outcome];
  const summary = builds.map(c => n(c.different_bytes));
  el("verifySummary").textContent = summary[0] + " differing positions before · " + summary[1] +
    " after. The four files alone cannot establish the cause.";
  const list = [];
  let omitted = 0;
  for (const [key,title,hint] of [
      ["cleared","Cleared","No longer differ"],
      ["persisted","Persisted","Same unequal bytes"],
      ["changed","Changed","Still unequal, new values"],
      ["introduced","Introduced","Only differ after rebuild"]]) {
    const g = v[key];
    const card = add(el("history"),"div");
    add(card,"b",title);
    add(card,"strong",n(g.bytes));
    add(card,"span",hint);
    omitted += g.omitted_ranges;
    for (const range of g.ranges) {
      el("historyRange").add(new Option(title + " · " + span(range),String(list.length)));
      list.push(range);
    }
  }
  for (const [side,check] of [["A",v.left_code],["B",v.right_code]]) {
    const column = add(el("codeChecks"),"div");
    add(column,"b","Code " + side + " · " + check.status,check.status === "changed" ? "change" : "");
    add(column,"span",n(check.sections_checked)+(check.sections_checked === 1 ? " executable section checked" : " executable sections checked"));
    if (check.changes.length) {
      const details = add(column,"details");
      add(details,"summary","Changed sections ("+n(check.changes.length)+")");
      for (const s of check.changes) {
        add(details,"p",s.name+" · "+status(s)+" · "+span(s.left)+" → "+span(s.right));
      }
    }
  }
  el("positions").hidden = !list.length;
  if (!list.length) return;
  function locate() {
    const target = list[el("historyRange").selectedIndex];
    el("locate").replaceChildren();
    for (const [index,c] of builds.entries()) {
      const hit = c.ranges.find(r => {
        const extent = r.left || r.right;
        return extent.start <= target.start && target.start < extent.end;
      });
      const label = names[c.id];
      if (!hit) {
        const match = index === 0 ? v.introduced : v.cleared;
        add(el("locate"),"span",label + (match.ranges.includes(target) ? " · No mismatch" : " · Range omitted"));
        continue;
      }
      const button = add(el("locate"),"button","Inspect " + label + " at " + n(target.start));
      button.onclick = () => {
        showBuild(index);
        selectRange(hit,true);
      };
    }
    el("historyNote").textContent = omitted ? n(omitted)+" history ranges omitted across categories." : "";
  }
  el("historyRange").onchange = locate;
  locate();
}
