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
  el("trace").hidden = !choices.length;
  if (!choices.length) return;
  const select = el("field");
  select.replaceChildren();
  choices.forEach((c,i)=>select.add(new Option(c.label,String(i))));
  select.onchange = () => {
    const {source,item} = choices[select.selectedIndex];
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
