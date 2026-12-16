// All counts are from the full comparison. Only the shortcut to the byte map
// depends on the retained range list.
function showLayout(view) {
  el("layoutEffects").hidden = !view;
  if (!view) return;
  const labels = {
    string_table:"String table", reference:"Linked reference", intact_move:"Intact move",
    shifted_match:"Shifted match", moved_reference:"Moved reference",
    content:"Other content", unresolved:"Unresolved"
  };
  const bar = el("layoutBar"), legend = el("layoutLegend"), menu = el("layoutSelection");
  el("layoutTotal").textContent = n(pair.different_bytes) + " differing " +
    (pair.different_bytes === 1 ? "position" : "positions");
  bar.replaceChildren();
  legend.replaceChildren();
  menu.replaceChildren();
  const choices = [];
  const byName = new Map(pair.sections.map(s => [s.name,s]));
  function option(title, row, sample) {
    menu.add(new Option(title,String(choices.length)));
    choices.push({row,sample});
  }
  for (const row of view.sections) {
    if (!row.samples.length) option(row.name + " · Placement only",row);
    for (const s of row.samples) {
      option(row.name + " · " + labels[s.kind] + " · " + n(row.counts[s.kind]),row,s);
    }
  }
  if (view.outside_overlap) {
    option("Outside matched sections · " + n(view.outside_overlap),null,{kind:"unresolved"});
  }
  function best(key) {
    let bestIndex = -1, maximum = -1;
    choices.forEach(({row,sample},i) => {
      if (sample?.kind !== key) return;
      const count = row ? row.counts[key] : view.outside_overlap;
      if (count > maximum) {bestIndex = i; maximum = count;}
    });
    return bestIndex;
  }
  function choose(i) {
    menu.selectedIndex = i;
    menu.onchange();
  }
  for (const [key,title] of Object.entries(labels)) {
    const count = view.totals[key];
    if (!count) continue;
    const piece = add(bar,"span",undefined,key);
    piece.style.width = count * 100 / pair.different_bytes + "%";
    const button = add(legend,"button");
    button.value = key;
    add(button,"i",undefined,key);
    add(button,"span",title);
    add(button,"b",n(count));
    button.onclick = () => choose(best(key));
  }
  menu.onchange = () => {
    const i = menu.selectedIndex;
    const {row,sample} = choices[i];
    el("layoutLink").href = "#" + pair.id + "/layout/" + i;
    for (const button of legend.children) button.setAttribute("aria-pressed",button.value === sample?.kind);
    const proof = el("layoutProof");
    proof.replaceChildren();
    let hit;
    if (row) {
      explainPlacement(proof,row,sample,byName.get(row.name));
      if (sample) hit = pair.ranges.find(r => {
        const extent = r.left || r.right;
        return extent.start <= sample.offset && sample.offset < extent.end;
      });
      if (sample && !hit) {
        const point = {start:sample.offset,end:sample.offset+1,region:row.name};
        hit = {left:point,right:point,sample:true};
      }
    } else {
      add(proof,"b",n(view.outside_overlap) + " positions outside same-section overlaps");
      const details = add(proof,"div",undefined,"other-counts");
      for (const [key,text] of [["cross_section","Different sections"],["section_edge","Section on one side"],
                               ["non_section","Outside sections"],["eof","End of file"]]) {
        add(details,"span",text + " · " + n(view.outside[key]));
      }
      hit = pair.ranges.find(r => !r.left || !r.right || r.left.region !== r.right.region || !byName.has(r.left.region));
    }
    const button = el("layoutInspect");
    button.disabled = !hit;
    button.textContent = hit?.sample ? "Inspect sample" : hit ? "Inspect range" :
      sample ? "Range omitted" : "No shared mismatch";
    button.onclick = hit ? () => {
      selectRange(hit,true);
      el("byteMap").scrollIntoView({block:"start"});
    } : null;
  };
  const first = ["intact_move","shifted_match","moved_reference","string_table","reference","content","unresolved"]
    .find(k => view.totals[k]);
  choose(best(first));
}

function explainPlacement(proof,row,sample,section) {
  const signed = value => (value > 0 ? "+" : "") + n(value) + " B";
  const line = add(proof,"div",undefined,"placement");
  add(line,"code","A " + span(section.left) + " → B " + span(section.right));
  add(line,"b","Shift " + signed(row.shift) + " · Size change " + signed(row.size_change));
  if (row.follows) {
    const endDelta = row.shift-row.gap_change;
    add(proof,"p","After " + row.follows + " · Previous end shift " + signed(endDelta) +
        " · Gap change " + signed(row.gap_change) + " · Start shift " + signed(row.shift),"meta");
  }
  if (!sample) {
    add(proof,"p",row.overlap ? "All bytes at shared file offsets match." :
      "These section intervals do not overlap. Their movement receives no positional credit.");
    return;
  }
  const notes = {
    intact_move:"Both sections contain exactly the same bytes. At this offset, both bytes match their shifted counterparts.",
    shifted_match:"This section also has edits. At this offset, both bytes match their shifted counterparts.",
    moved_reference:"The section moved. Each shifted counterpart either matches or belongs to a verified reference update.",
    string_table:"Replacing the compilation directory reproduces the entire string table. This position is in the shared interval.",
    reference:"The encoded offset changed by the directory length difference. It still points to the same string.",
    content:"The bytes differ at the same position within the section. Their cause is unverified.",
    unresolved:"At least one shifted counterpart is absent or differs without a verified reference update."
  };
  add(proof,"p",notes[sample.kind]);
  const p = sample.offset;
  const checks = add(proof,"div",undefined,"checks");
  add(checks,"code","A[" + p + "] ≠ B[" + p + "]");
  if (sample.kind === "intact_move" || sample.kind === "shifted_match") {
    add(checks,"code","A[" + p + "] = B[" + (p+row.shift) + "]");
    add(checks,"code","B[" + p + "] = A[" + (p-row.shift) + "]");
  }
  for (const field of sample.encodings || []) {
    add(checks,"code",(field.storage === "field" ? "Field" : "RELA addend") +
        " A " + span(field.left) + " → B " + span(field.right) + " · " + signed(pair.dwarf.table_delta));
  }
}
