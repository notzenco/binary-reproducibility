// These counts partition file positions independently of the section layout.
function showLinker(link, warnings) {
  el("linkerEvidence").hidden = !link;
  if (!link) return;
  const code = el("linkerCode");
  code.className = link.code_status === "changed" ? "change" : link.code_status === "unchanged" ? "ok" : "meta";
  code.textContent = "Executable sections · " + link.code_status;
  const fields = [link.identifier,link.signature].filter(Boolean);
  const group = el("linkerFields"), detail = el("linkerDetail"), inspect = el("linkerInspect");
  const path = pair.id === "original" && report.linked_experiment?.original_path;
  const note = link.signature ? " Signature validity was not checked." : "";
  el("linkerNote").textContent = (pair.attribution
    ? "The layout view groups these same positions by section. Count each position once."
    : "An identifier alone cannot establish file identity.") + note;
  group.replaceChildren();
  for (const field of fields) warnings.push(...field.warnings);
  [...fields,null].forEach((field,i) => {
    const button = add(group,"button");
    const count = field ? field.at_offsets : link.other_bytes;
    add(button,"span",field ? field.kind : "Other positions");
    add(button,"strong",n(count));
    add(button,"small",field ? status(field) : "outside fields");
    button.onclick = () => {
      for (const b of group.children) b.setAttribute("aria-pressed",b === button);
      el("linkerLink").href = "#" + pair.id + "/linker/" + i;
      detail.replaceChildren();
      let hit;
      if (field) {
        const locations = add(detail,"div",undefined,"sides");
        for (const [letter,side] of sides) {
          const loc = field[side], row = add(locations,"div",undefined,"side");
          const head = add(row,"div",undefined,"side-title");
          add(head,"span",letter,"tag");
          head.append(loc ? loc.source : field.warnings.some(s=>s.startsWith(letter+" ·")) ? "Unavailable" : "Absent");
          if (!loc) continue;
          add(row,"div",span(loc.span),"address");
          add(row,"span","Payload SHA-256","meta");
          add(row,"code",loc.sha256);
        }
        const p = field.first_mismatch;
        const moved = field.left && field.right && span(field.left.span) !== span(field.right.span);
        const text = moved ? "The payload moved or changed size. Its positions stay in Other positions." :
          p !== null ? "First mismatch at file offset " + n(p) + ". Only bytes inside the same payload interval count here." :
          field.status === "equal" ? "The payloads match. The whole-file verdict still uses every byte." :
          "No comparable payload interval. All affected positions stay in Other positions.";
        add(detail,"p",text,"hint");
        if (p !== null) {
          hit = pair.ranges.find(r => r.left && r.left.start <= p && p < r.left.end);
          if (!hit) {
            const point = {start:p,end:p+1,region:field.kind};
            hit = {left:point,right:point,sample:true};
          }
        }
      } else {
        add(detail,"b",n(count) + (count === 1 ? " differing position" : " differing positions") +
          " outside comparable linker fields");
        if (path) add(detail,"p","The fixture embeds file!() in program data at " + span(path) +
          ". The differing letters are in alpha and bravo.","hint");
        // A retained range can straddle a field boundary. Ignore only its covered part.
        const spans = fields.filter(f=>f.at_offsets).map(f=>f.left.span).sort((a,b)=>a.start-b.start);
        hit = pair.ranges.find(r => {
          const extent = r.left || r.right;
          if (path) return extent.start < path.end && path.start < extent.end;
          let p = extent.start;
          for (const s of spans) if (s.start <= p && p < s.end) p = s.end;
          return p < extent.end;
        });
        if (hit) add(detail,"p","Retained range " + span(hit.left || hit.right) + " · " + (hit.left || hit.right).region,"hint");
      }
      inspect.disabled = !hit;
      inspect.textContent = hit?.sample ? "Inspect sample" : hit ? "Inspect mismatch" : count ? "Range omitted" : "No mismatch here";
      inspect.onclick = hit ? () => {
        selectRange(hit,true);
        el("byteMap").scrollIntoView({block:"start"});
      } : null;
    };
  });
  group.firstChild.click();
}
