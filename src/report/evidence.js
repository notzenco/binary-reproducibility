function showEvidence(d) {
  const panel = el("evidence");
  panel.hidden = !d || (!d.units && !d.references.length);
  if (panel.hidden) return;
  const elf = pair.left.format === "ELF 64";
  const label = name => name.split(",").pop();
  const codeName = elf ? "Executable code" : "__text";
  const code = el("codeStatus");
  code.textContent = d.text_identical === null ? "" : d.text_identical ? "✓  "+codeName+" matches" : "≠  "+codeName+" differs";
  code.className = d.text_identical ? "ok" : "change";
  const facts = el("facts");
  facts.replaceChildren();
  function fact(title, value) {
    const div = add(facts,"div");
    add(div,"strong",value);
    add(div,"span",title);
  }
  if (d.table_delta !== null) {
    const delta = d.table_delta;
    fact("String table size",delta === 0 ? "Unchanged" : (delta>0?"+":"") + n(delta) + " B");
    fact("Linked references",n(d.linked_references));
    fact("Sections moved intact",n(d.moved_unchanged));
  } else {
    fact("Units compared",n(d.units));
    fact("Changed attributes",n(d.attributes.filter(a=>a.changed).length));
    fact("Shifted references",n(d.references.reduce((sum,r)=>sum+r.shifted,0)));
  }
  const advice = el("advice");
  advice.replaceChildren();
  for (const [label, text] of [["Alternatives",pair.finding.alternative],["Verify",pair.finding.verification]]) {
    if (text) {
      const line = add(advice,"p");
      add(line,"b",label + "  ");
      line.append(text);
    }
  }
  const choices = [];
  for (const a of d.attributes.slice().sort((a,b)=>Number(b.changed)-Number(a.changed))) {
    choices.push({source:elf ? ".debug_info" : "__DWARF,__debug_info", item:a,
      label:"Unit "+a.unit+" · "+a.name+" · "+(a.changed?"changed":"same")});
  }
  const refs = el("refs");
  refs.replaceChildren();
  el("referenceDetails").hidden = !d.references.length;
  el("referenceDetails").open = false;
  for (const g of d.references) {
    const row = add(refs,"div",undefined,"refrow");
    add(row,"code",label(g.section));
    add(row,"span",n(g.compared)+" paired · "+n(g.shifted)+" shifted · "+n(g.linked)+" linked");
    add(row,"span",n(g.changed_targets)+" changed targets · "+n(g.shifted_bytes)+" changed offset bytes");
    g.samples.forEach((sample,i) => choices.push({source:g.section,item:sample,
       label:label(g.section)+" · "+sample.name+" · shift "+(i+1)}));
  }
  showFlow(d,choices);
  el("trace").hidden = !choices.length;
  if (!choices.length) return;
  const select = el("field");
  select.replaceChildren();
  choices.forEach((c,i)=>select.add(new Option(c.label,String(i))));
  select.onchange = () => {
    const {source,item} = choices[select.selectedIndex];
    el("fieldLink").href = "#" + pair.id + "/field/" + select.selectedIndex;
    const hit = fieldRange(item);
    const inspect = el("inspectField");
    inspect.disabled = !hit;
    inspect.textContent = hit ? "Inspect differences" : "No retained difference";
    inspect.onclick = () => {
      selectRange(hit,true);
      el("byteMap").scrollIntoView({block:"start"});
    };
    const links = el("links");
    links.replaceChildren();
    for (const [letter,key] of sides) {
      const loc = item[key];
      const row = add(links,"div",undefined,"tracerow");
      add(row,"b",letter,"tag");
      add(row,"code",label(source)+" "+span(loc.field));
      if (loc.relocation) {
        add(row,"span","via","arrow");
        add(row,"code","RELA addend "+span(loc.relocation),"relocation");
      }
      if (source !== loc.section) {
        add(row,"span","→","arrow");
        add(row,"code",label(loc.section)+" "+span(loc.string));
      } else {
        add(row,"span","inline string","meta");
      }
    }
  };
  select.onchange();
}

// Prefer the encoded offset (or its explicit addend), then the target string.
function fieldRange(item) {
  for (const part of ["relocation","field","string"]) {
    const range = pair.ranges.find(r => sides.some(([,side]) => {
      const loc = item[side][part];
      const hit = r[side];
      return hit && loc && loc.start < loc.end && hit.start < loc.end && loc.start < hit.end;
    }));
    if (range) return range;
  }
}

function showFlow(d,choices) {
  const flow = el("referenceFlow");
  flow.replaceChildren();
  flow.hidden = !d.linked_references;
  if (flow.hidden) return;
  function node(title,value) {
    const box = add(flow,"div",undefined,"node");
    add(box,"code",title);
    add(box,"span",value);
  }
  node("DW_AT_comp_dir","Unit " + d.table_unit + " · directory replaced");
  node(pair.left.format === "ELF 64" ? ".debug_str" : "__debug_str",
       (d.table_delta > 0 ? "+" : "") + n(d.table_delta) + " bytes");
  const group = add(flow,"div",undefined,"destinations");
  for (const g of d.references.filter(g => g.linked)) {
    const index = choices.findIndex(c => c.source === g.section && c.item.linked);
    const button = add(group,index < 0 ? "span" : "button");
    add(button,"code",g.section.split(",").pop());
    add(button,"b",n(g.linked));
    if (index >= 0) {
      button.title = "Inspect a linked reference in " + g.section;
      button.onclick = () => {
        el("field").selectedIndex = index;
        el("field").onchange();
        el("field").focus();
      };
    }
  }
}
