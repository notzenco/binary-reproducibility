function showAlignment(view) {
  el("alignment").hidden = !view;
  if (!view) return;
  const segments = view.segments;
  const state = el("alignmentStatus");
  state.textContent = view.complete ? "Complete" : "Partial";
  state.className = "eyebrow " + (view.complete ? "ok" : "change");
  el("alignmentStats").textContent = bytes(view.matched_bytes) + " matched · " +
    bytes(view.shifted_bytes) + " at shifted offsets · " + n(view.edit_count) +
    (view.edit_count === 1 ? " edit" : " edits");
  const select = el("alignmentRange");
  select.replaceChildren();
  let best = -1;
  let longest = 0;
  const shifted = s => s.kind === "equal" && s.left.start !== s.right.start;
  const length = r => r.end - r.start;
  const names = {equal:"Match", insertion:"Insertion", deletion:"Deletion",
                 replacement:"Replacement", unresolved:"Unresolved"};
  segments.forEach((s,i) => {
    const label = shifted(s) ? "Shifted match" : names[s.kind];
    const size = length(s.left) === length(s.right) ? bytes(length(s.left)) :
      n(length(s.left)) + " → " + n(length(s.right)) + " B";
    select.add(new Option((i+1) + "/" + segments.length + " · " + label + " · " + size,String(i)));
    if (shifted(s) && length(s.left)>longest) {
      best = i;
      longest = length(s.left);
    }
  });
  select.selectedIndex = best >= 0 ? best : segments.findIndex(s=>s.kind !== "equal");
  const prev = el("alignPrev"), next = el("alignNext");
  function inspectAlignment() {
    const i = select.selectedIndex;
    const s = segments[i];
    el("alignmentLink").href = "#" + pair.id + "/aligned/" + i;
    prev.disabled = i === 0;
    next.disabled = i+1 === segments.length;
    const cards = el("alignmentSides"), map = el("alignmentMap");
    cards.replaceChildren();
    map.replaceChildren();
    const scale = 100 / Math.max(pair.left.size,pair.right.size,1);
    for (const [letter,key] of sides) {
      const lane = add(map,"div",undefined,"lane");
      add(lane,"span",letter);
      const track = add(lane,"div",undefined,"track");
      for (const seg of segments) {
        const r = seg[key];
        if (!length(r) && seg !== s) continue;
        const style = seg === s ? "selected" : seg.kind === "equal" ? "aligned" :
          seg.kind === "unresolved" ? "unknown" : "gap";
        const bar = add(track,"div",undefined,style);
        bar.style.left = "min(" + r.start*scale + "%, calc(100% - 3px))";
        bar.style.width = length(r)*scale+"%";
      }
      add(lane,"span",n(pair[key].size)+" B","size");
      const card = add(cards,"div",undefined,"side");
      const title = add(card,"div",undefined,"side-title");
      add(title,"span",letter,"tag");
      title.append(length(s[key]) ? bytes(length(s[key])) : "Empty interval");
      add(card,"p",span(s[key]),"address");
    }
    const delta = s.right.start-s.left.start;
    el("alignmentNote").textContent = s.kind === "unresolved" ? view.warning :
      shifted(s) ? "The same bytes start " + bytes(Math.abs(delta)) +
        (delta>0 ? " later" : " earlier") + " in B." :
      s.kind === "equal" ? "These bytes match at the same file offsets." :
      "This interval is a possible " + s.kind + " from A to B.";
  }
  select.onchange = inspectAlignment;
  for (const [button,step] of [[prev,-1],[next,1]]) {
    button.onclick = () => {
      select.selectedIndex += step;
      inspectAlignment();
      if (button.disabled) select.focus();
    };
  }
  inspectAlignment();
}
