// Runs in a world of its own beside the page (see browser.rs, `ask`): it reads what is there and
// says where a control is. It is one function because the browser takes one at a time.
async function (what, args) {
  const clean = (text) => (text ?? "").replace(/\s+/g, " ").trim();
  const all = function* (root) {
    for (const element of root.querySelectorAll("*")) { yield element; if (element.shadowRoot) yield* all(element.shadowRoot); }
  };
  const seen = (element) => {
    if (!element.getClientRects().length) return false;
    const style = getComputedStyle(element);
    return style.visibility === "visible" && style.display !== "none" && Number(style.opacity) > 0.01 && !element.closest("[aria-hidden='true'], [inert]");
  };
  const FIELD = "input:not([type=button]):not([type=submit]):not([type=reset]):not([type=image]):not([type=hidden]), textarea, select, [contenteditable=''], [contenteditable='true'], [role=textbox], [role=combobox]";
  const ACTS = "a[href], button, summary, [role=button], [role=link], [role=tab], [role=menuitem], [role=option], [role=checkbox], [role=radio], [role=switch], input, textarea, select, [onclick]";
  const nameOf = (element) => {
    const by = element.getAttribute("aria-labelledby");
    if (by) { const text = clean(by.split(/\s+/).map((id) => element.getRootNode().getElementById?.(id)?.textContent ?? "").join(" ")); if (text) return text; }
    const label = clean(element.getAttribute("aria-label"));
    if (label) return label;
    if (element.labels?.length) { const text = clean([...element.labels].map((one) => one.innerText).join(" ")); if (text) return text; }
    if (element.matches("input[type=button], input[type=submit], input[type=reset]")) return clean(element.value) || (element.type === "submit" ? "Submit" : "");
    if (!element.matches(FIELD)) { const text = clean(element.innerText); if (text) return text; }
    const inside = element.querySelector?.("img[alt], svg title");
    return clean(element.getAttribute("alt") ?? element.getAttribute("title") ?? element.getAttribute("placeholder") ?? inside?.getAttribute?.("alt") ?? inside?.textContent ?? element.getAttribute("name"));
  };
  const find = (target, wanted) => {
    if (target.startsWith("css=")) {
      let found;
      try { found = [...document.querySelectorAll(target.slice(4))]; } catch { return { error: `“${target.slice(4)}” is not a selector.` }; }
      return { list: found.filter(seen) };
    }
    const asked = clean(target), low = asked.toLowerCase();
    const every = [...all(document)].filter((element) => element.matches(wanted) && seen(element)).map((element) => ({ element, name: nameOf(element), also: clean(element.getAttribute("placeholder")) }));
    const tests = [(text) => text === asked, (text) => text.toLowerCase() === low, (text) => text.toLowerCase().includes(low)];
    for (const test of tests) {
      const list = every.filter(({ name, also }) => (name && test(name)) || (also && test(also))).map(({ element }) => element);
      // A link around a button of the same name is one thing to a person: the innermost counts.
      const inner = list.filter((one) => !list.some((other) => other !== one && one.contains(other)));
      if (inner.length) return { list: inner };
    }
    return { list: [] };
  };
  const text = () => clean(document.body?.innerText);

  if (what === "locate") {
    let { list, error } = find(args.target, args.fields ? FIELD : ACTS);
    if (error) return { error };
    // Something without a role can still be pressed, such as a card or a list row.
    if (!list.length && !args.fields && !args.target.startsWith("css=")) {
      const asked = clean(args.target);
      const exact = [...all(document)].filter((element) => seen(element) && clean(element.innerText) === asked);
      list = exact.filter((one) => !exact.some((other) => other !== one && one.contains(other)));
    }
    if (!list.length) return { missing: true };
    if (args.nth === 0 && list.length > 1) return { error: `${list.length} things are called “${args.target}”. Say which with “nth”, or name it with “css=”.` };
    const element = list[Math.max(0, args.nth - 1)];
    if (!element) return { error: `There are only ${list.length} of “${args.target}”.` };
    if (element.disabled || element.getAttribute("aria-disabled") === "true") return { waiting: `“${args.target}” is switched off.` };
    element.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    await new Promise((go) => setTimeout(go, 60));
    const box = element.getClientRects()[0] ?? element.getBoundingClientRect();
    const x = box.left + box.width / 2, y = box.top + box.height / 2;
    let top = document.elementFromPoint(x, y);
    while (top?.shadowRoot?.elementFromPoint(x, y) && top.shadowRoot.elementFromPoint(x, y) !== top) top = top.shadowRoot.elementFromPoint(x, y);
    const label = [...(element.labels ?? [])];
    if (!top || !(element.contains(top) || top.contains(element) || label.some((one) => one.contains(top)))) {
      return { waiting: `“${args.target}” is covered by ${top ? `“${clean(top.innerText || nameOf(top)).slice(0, 60) || top.tagName.toLowerCase()}”` : "nothing that can be reached"}.` };
    }
    if (args.option !== undefined) {
      if (element.tagName !== "SELECT") return { error: `“${args.target}” is not a list to choose from. Click it and then its option.` };
      const wanted = clean(args.option).toLowerCase();
      const option = [...element.options].find((one) => clean(one.label).toLowerCase() === wanted || one.value.toLowerCase() === wanted);
      if (!option) return { error: `“${args.target}” has no option “${args.option}”. It has: ${[...element.options].slice(0, 12).map((one) => clean(one.label)).join(", ")}.` };
      element.value = option.value;
      element.dispatchEvent(new Event("input", { bubbles: true }));
      element.dispatchEvent(new Event("change", { bubbles: true }));
      return { done: true };
    }
    return { x, y, password: element.type === "password", file: element.type === "file", editable: element.matches(FIELD) };
  }
  if (what === "select-all") {
    const element = document.activeElement?.shadowRoot?.activeElement ?? document.activeElement;
    if (!element?.matches(FIELD)) return { error: "The field did not take the focus." };
    if (element.select) element.select(); else getSelection().selectAllChildren(element);
    return { empty: !(element.value ?? element.textContent) };
  }
  if (what === "has") return text().toLowerCase().includes(clean(args.text).toLowerCase())
    || [...document.querySelectorAll("input, textarea")].some((one) => one.type !== "password" && seen(one) && clean(one.value).toLowerCase() === clean(args.text).toLowerCase());
  if (what === "ready") return document.readyState === "complete";
  if (what === "height") return Math.min(Math.ceil(document.documentElement.scrollHeight), 6000);
  if (what === "outline") {
    const lines = [];
    for (const element of all(document)) {
      if (lines.length >= 120) break;
      if (!element.matches(`h1, h2, h3, h4, ${ACTS}, [role=alert], [role=dialog]`) || !seen(element)) continue;
      const name = nameOf(element).slice(0, 80), tag = element.tagName;
      const kind = /^H[1-4]$/.test(tag) ? `heading ${tag[1]}` : element.getAttribute("role") || { A: "link", BUTTON: "button", SUMMARY: "button", SELECT: "list", TEXTAREA: "text field", INPUT: ["checkbox", "radio", "submit", "button", "file", "password"].includes(element.type) ? element.type : "text field" }[tag] || "part";
      if (!name && !element.matches(FIELD)) continue;
      const states = [element.disabled && "off", element.checked && "checked", element.getAttribute("aria-expanded") === "true" && "open", element.getAttribute("aria-selected") === "true" && "chosen", element.type !== "password" && element.matches("input, textarea") && element.value && !["checkbox", "radio", "submit", "button"].includes(element.type) && `holds “${clean(element.value).slice(0, 40)}”`, element.matches("select") && element.selectedOptions[0] && `set to “${clean(element.selectedOptions[0].label)}”`, element.matches(":invalid") && "not valid"].filter(Boolean);
      const line = `${kind} “${name}”${states.length ? ` (${states.join(", ")})` : ""}`;
      if (line !== lines[lines.length - 1]) lines.push(line);
    }
    // What a person who cannot see the page would miss.
    const unnamed = [...all(document)].filter((element) => element.matches(ACTS) && seen(element) && !nameOf(element)).length;
    const pictures = [...document.images].filter((one) => seen(one) && !one.hasAttribute("alt")).length;
    const root = document.documentElement;
    return { lines, text: text().slice(0, 2000), unnamed, pictures, wide: root.scrollWidth > root.clientWidth + 1 ? root.scrollWidth : 0, width: root.clientWidth };
  }
  return null;
}
