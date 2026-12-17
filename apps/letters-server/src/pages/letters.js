// The server's own behaviour on top of yewi's: a right click on a row of a file table, or the menu key
// with the row's name in focus, opens the row's menu where the pointer is. A row with no menu keeps the
// browser's own. Rows are picked as in a file manager, with Ctrl or Cmd for one more and Shift for a run, and
// what is picked is moved or thrown away together.
(() => {
  const AT = "lt-context";
  const menuOf = (row) => row.querySelector(".lt-file__more [data-yi-popover] > [popover]");
  const show = (surface, x, y) => {
    if (surface.matches(":popover-open")) surface.hidePopover();
    surface.classList.add(AT);
    surface.showPopover();
    // Kept on the page, however near its edge the pointer is.
    const { width, height } = surface.getBoundingClientRect();
    const fit = (at, size, room) => Math.max(4, Math.min(at, room - size - 4));
    surface.style.left = `${fit(x, width, innerWidth)}px`;
    surface.style.top = `${fit(y, height, innerHeight)}px`;
    surface.querySelector("[role^=menuitem]:not([aria-disabled=true])")?.focus();
  };
  // Whether a button of the pointer is held. A Mac asks for the menu as the button goes down, and the
  // browser closes a popover when a button that went down outside it comes up outside it: so the menu
  // waits for the button to come up.
  let held = false;
  let waiting;
  const released = () => {
    held = false;
    const shown = waiting;
    waiting = undefined;
    // After the browser has done with the release.
    if (shown) setTimeout(shown);
  };
  document.addEventListener("pointerdown", () => { held = true; waiting = undefined; }, true);
  document.addEventListener("pointerup", released, true);
  document.addEventListener("pointercancel", released, true);
  document.addEventListener("contextmenu", (event) => {
    const row = event.target instanceof Element && event.target.closest("tr.yi-table__row");
    const surface = row && menuOf(row);
    // A right click in a menu that is open keeps what it shows.
    if (!surface || surface.contains(event.target)) return;
    event.preventDefault();
    const shown = () => show(surface, event.clientX, event.clientY);
    if (held) waiting = shown;
    else shown();
  });
  // A file chosen to import says when it was last changed, which dates the document made of it.
  document.addEventListener("change", (event) => {
    const input = event.target;
    const told = input instanceof HTMLInputElement && input.type === "file" && input.form?.elements.namedItem("modified");
    if (!(told instanceof HTMLInputElement)) return;
    const file = input.files?.[0];
    told.value = file ? String(Math.floor(file.lastModified / 1000)) : "";
  }, true);
  // Picking rows. A row that can be asked about says how a question names it (`data-pick`), and the bar
  // that is shown while any is picked says where the question to move them is asked.
  const PICKED = "yi-table__row--selected";
  const bar = document.querySelector(".lt-picked");
  const rows = () => [...document.querySelectorAll("tr[data-pick]")];
  const picked = () => rows().filter((row) => row.classList.contains(PICKED));
  // The row a run picked with Shift starts from.
  let first;
  const pick = (row, on) => {
    row.classList.toggle(PICKED, on);
    if (on) row.setAttribute("aria-selected", "true");
    else row.removeAttribute("aria-selected");
  };
  const told = () => {
    const count = picked().length;
    if (!bar) return;
    bar.hidden = count === 0;
    bar.querySelector(".lt-picked__count").textContent = `${count} selected`;
    // A folder is thrown away by an owner of its space alone.
    const folders = picked().some((row) => row.dataset.pick.startsWith("folder="));
    bar.querySelector("[data-picked=trash]").disabled = folders && !("owns" in bar.dataset);
  };
  const clear = () => { rows().forEach((row) => pick(row, false)); first = undefined; told(); };
  // Asks `what` about every picked row.
  const askAll = (what) => { location.href = bar.dataset.ask + what + picked().map((row) => `&${row.dataset.pick}`).join(""); };
  if (bar) {
    document.addEventListener("click", (event) => {
      const target = event.target instanceof Element ? event.target : undefined;
      if (!target || target.closest("dialog, [popover]") && !target.closest("tr[data-pick] [role^=menuitem]")) return;
      const act = target.closest("[data-picked]")?.dataset.picked;
      if (act === "move" || act === "trash") return askAll(act);
      if (act === "clear") return clear();
      const row = target.closest("tr[data-pick]");
      // To move or throw away one of several picked rows from its menu does it to them all.
      const asks = row && target.closest("a[href*='ask=move'], a[href*='ask=trash']");
      if (asks && row.classList.contains(PICKED) && picked().length > 1) {
        event.preventDefault();
        return askAll(asks.href.includes("ask=trash") ? "trash" : "move");
      }
      if (target.closest("[popover]")) return;
      if (!row) {
        // A click on the page beside the rows lets them go. One on a link or a button does what that does.
        if (!target.closest("a, button, label, input")) clear();
        return;
      }
      const all = rows();
      if (event.shiftKey && first && all.includes(first)) {
        const [from, to] = [all.indexOf(first), all.indexOf(row)].sort((a, b) => a - b);
        all.forEach((each, at) => pick(each, at >= from && at <= to));
      } else if (event.ctrlKey || event.metaKey) {
        pick(row, !row.classList.contains(PICKED));
        first = row;
      } else if (!target.closest("a, button, label, input")) {
        all.forEach((each) => pick(each, each === row));
        first = row;
      } else {
        return;
      }
      // With a key held, a click on a row's name picks the row and opens nothing.
      event.preventDefault();
      told();
    }, true);
    // A press on a row picks it: it selects no text between two places, and does not leave the table's
    // own frame in focus, which the next key held would ring.
    document.addEventListener("mousedown", (event) => {
      const target = event.target instanceof Element ? event.target : undefined;
      if (!target?.closest("tr[data-pick]") || target.closest("[popover]")) return;
      if (event.shiftKey || !target.closest("a, button, label, input")) event.preventDefault();
    }, true);
    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && picked().length && !document.querySelector("dialog[open], :popover-open")) clear();
    });
  }
  // Closed, the menu is its button's again. `toggle` does not bubble.
  document.addEventListener("toggle", (event) => {
    const surface = event.target;
    if (!(surface instanceof Element) || event.newState !== "closed" || !surface.classList.contains(AT)) return;
    surface.classList.remove(AT);
    surface.style.left = surface.style.top = "";
  }, true);
})();

// The search box. Filters are typed (`in:Family`, `author:sam`), and the box offers them and their values
// under itself: nothing is highlighted until asked for, so Enter still runs the search. On a page of what
// a search found, the rows that a look inside documents finds are read as they are found and put under
// the last row, and the box shows how far the look is and stops it.
(() => {
  const form = document.querySelector("form.lt-search");
  const input = form?.querySelector("input[name=q]");
  if (!form || !input) return;
  const list = form.querySelector(".lt-suggest");
  const fold = (text) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
  const day = (ago) => new Date(Date.now() - ago * 864e5).toISOString().slice(0, 10);
  const KEYS = [
    ["in:", "A space or a folder"],
    ["author:", "Someone who wrote in it"],
    ["is:", "A kind: folder, document, shared, editing"],
    ["after:", "Changed on or after a day"],
    ["before:", "Changed before a day"],
    ["name:", "A word in the name only"],
    ["text:", "A word in the text only"],
  ];
  const KINDS = [
    ["document", "Documents only"], ["folder", "Folders only"], ["shared", "Shared with others"],
    ["editing", "Open by someone now"], ["conflict", "Conflicted copies"],
  ];
  const days = () => [
    [day(7), "A week ago"], [day(30), "A month ago"], [`${new Date().getFullYear()}-01-01`, "The start of this year"],
  ];

  // The word the caret is in: from the last space that no quotes hold.
  const word = () => {
    const before = input.value.slice(0, input.selectionStart ?? input.value.length);
    let start = 0, quoted = false;
    [...before].forEach((letter, at) => {
      if (letter === '"') quoted = !quoted;
      else if (/\s/.test(letter) && !quoted) start = at + 1;
    });
    // Counted in UTF-16 units, as the caret is.
    start = [...before].slice(0, start).join("").length;
    return { start, end: before.length, text: before.slice(start) };
  };
  let offers = [], chosen = -1, at = { start: 0, end: 0 }, asked;
  const draw = () => {
    list.hidden = offers.length === 0;
    input.setAttribute("aria-expanded", String(offers.length > 0));
    list.replaceChildren();
    if (!offers.length) return input.removeAttribute("aria-activedescendant");
    const rows = document.createElement("div");
    rows.className = "yi-query-input__list";
    rows.setAttribute("role", "listbox");
    rows.setAttribute("aria-label", "Filters");
    rows.id = "lt-offers";
    offers.forEach((offer, nth) => {
      const row = document.createElement("div");
      row.className = "yi-query-input__option" + (nth === chosen ? " yi-query-input__option--active" : "");
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", String(nth === chosen));
      row.id = `lt-offer-${nth}`;
      row.dataset.offer = String(nth);
      const token = document.createElement("span");
      token.className = "yi-query-input__token";
      token.textContent = offer.shown;
      const says = document.createElement("span");
      says.className = "yi-query-input__description";
      says.textContent = offer.says;
      row.append(token, says);
      rows.append(row);
    });
    const keys = document.createElement("p");
    keys.className = "lt-suggest__keys";
    for (const [key, does] of [["↓", ""], ["↑", "choose"], ["Tab", "take"], ["Enter", chosen < 0 ? "search" : "take"]]) {
      const cap = document.createElement("kbd");
      cap.textContent = key;
      keys.append(cap);
      if (does) keys.append(Object.assign(document.createElement("span"), { textContent: does }));
    }
    list.append(rows, keys);
    if (chosen < 0) input.removeAttribute("aria-activedescendant");
    else input.setAttribute("aria-activedescendant", `lt-offer-${chosen}`);
  };
  const close = () => { asked?.abort(); offers = []; chosen = -1; draw(); };
  const value = (key, text) => ({ shown: `${key}:${text}`, put: `${key}:${/\s/.test(text) ? `"${text}"` : text} ` });
  const show = (found) => { offers = found.slice(0, 8); chosen = -1; draw(); };
  const refresh = () => {
    asked?.abort();
    const typed = word();
    at = typed;
    const colon = typed.text.indexOf(":");
    if (colon < 0) {
      const keys = KEYS.filter(([key]) => key.startsWith(typed.text.toLowerCase()))
        .map(([key, says]) => ({ shown: key, says, put: key, more: true }));
      const here = form.dataset.within;
      const narrowed = /(^|\s)in:/i.test(input.value);
      return show(here && !typed.text && !narrowed ? [{ shown: here, says: "Only this folder", put: `${here} ` }, ...keys] : keys);
    }
    const key = typed.text.slice(0, colon).toLowerCase();
    const part = typed.text.slice(colon + 1).replaceAll('"', "");
    const starts = ([text]) => fold(text).startsWith(fold(part));
    if (key === "is") return show(KINDS.filter(starts).map(([text, says]) => ({ ...value(key, text), says })));
    if (key === "after" || key === "before") return show(days().filter(starts).map(([text, says]) => ({ ...value(key, text), says })));
    if (key !== "in" && key !== "author" && key !== "by") return show([]);
    // Places and people are the server's to tell: what this person can open.
    asked = new AbortController();
    const from = `${form.dataset.offers}?key=${encodeURIComponent(key)}&q=${encodeURIComponent(part)}`;
    fetch(from, { signal: asked.signal, headers: { accept: "application/json" } })
      .then((answer) => (answer.ok ? answer.json() : []))
      .then((found) => {
        const told = found.map((offer) => ({ ...value(key, offer.value), says: offer.says }));
        const here = form.dataset.within;
        const first = key === "in" && !part && here ? [{ shown: here, says: "Only this folder", put: `${here} ` }] : [];
        show([...first, ...told.filter((offer) => offer.put.trim() !== here)]);
      })
      .catch(() => {});
    return undefined;
  };
  const take = (nth = chosen < 0 ? 0 : chosen) => {
    const offer = offers[nth];
    if (!offer) return false;
    // In place of the word being typed, and of what is left of it after the caret.
    const rest = input.value.slice(at.end).replace(/^\S*\s?/, "");
    input.value = input.value.slice(0, at.start) + offer.put + rest;
    const caret = at.start + offer.put.length;
    input.focus();
    input.setSelectionRange(caret, caret);
    if (offer.more) refresh();
    else close();
    return true;
  };
  const move = (by) => {
    if (!offers.length) return refresh();
    chosen = chosen < 0 ? (by > 0 ? 0 : offers.length - 1) : (chosen + by + offers.length) % offers.length;
    return draw();
  };
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-autocomplete", "list");
  input.setAttribute("aria-controls", "lt-offers");
  input.setAttribute("aria-expanded", "false");
  for (const kind of ["input", "focus", "click"]) input.addEventListener(kind, refresh);
  input.addEventListener("blur", () => setTimeout(() => { if (document.activeElement !== input) close(); }, 150));
  input.addEventListener("keydown", (event) => {
    const open = offers.length > 0;
    let done = true;
    if (event.key === "ArrowDown") move(1);
    else if (event.key === "ArrowUp" && open) move(-1);
    else if (event.key === "Tab" && open && !event.shiftKey) take();
    else if (event.key === "Enter" && chosen >= 0) take();
    else if (event.key === "Escape" && open) close();
    else done = false;
    if (done) { event.preventDefault(); event.stopPropagation(); }
  }, true);
  list.addEventListener("mousedown", (event) => event.preventDefault());
  list.addEventListener("click", (event) => {
    const row = event.target instanceof Element && event.target.closest("[data-offer]");
    if (row) take(Number(row.dataset.offer));
  });
  form.addEventListener("submit", close);
  form.querySelector(".yi-search-input__clear button")?.addEventListener("click", () => {
    input.value = "";
    input.focus();
    refresh();
  });
  document.addEventListener("keydown", (event) => {
    const typing = event.target instanceof Element && event.target.closest("input, textarea, select, [contenteditable]");
    if (event.key !== "/" || typing || event.ctrlKey || event.metaKey || event.altKey) return;
    if (document.querySelector("dialog[open]")) return;
    event.preventDefault();
    input.focus();
    input.select();
  });

  // The look inside documents, on a page of what a search found.
  const page = document.querySelector(".lt-found[data-inside]");
  if (!page) return;
  const status = page.querySelector(".lt-found__status");
  const rows = page.querySelector("tbody");
  const count = form.querySelector(".lt-search__count");
  const many = (n) => n.toLocaleString();
  let looked = 0, of = 0, found = 0, reading, ended = false;
  const bar = (how) => {
    form.classList.toggle("lt-search--busy", how === "busy");
    form.classList.toggle("lt-search--held", how === "held");
    form.querySelector(".yi-search-input")?.toggleAttribute("aria-busy", how === "busy");
  };
  const far = () => {
    count.textContent = `${many(looked)} of ${many(of)}`;
    form.style.setProperty("--lt-looked", of ? String(looked / of) : "0");
  };
  const held = (said) => {
    bar("held");
    status.textContent = said ?? `Stopped after ${many(looked)} of ${many(of)} documents. What was found stays.`;
  };
  const tell = (line) => {
    if ("of" in line) of = line.of;
    if ("looked" in line) looked = line.looked;
    if (line.row) {
      const holder = document.createElement("tbody");
      holder.innerHTML = line.row;
      const row = holder.firstElementChild;
      if (row) {
        row.classList.add("lt-arrived");
        rows.append(row);
        found += 1;
        page.querySelector(".lt-found__list").hidden = false;
      }
    }
    if (line.also) {
      const name = [...rows.querySelectorAll("tr[data-found]")].find((row) => row.dataset.found === line.also);
      const file = name?.querySelector(".lt-file");
      if (file && !file.querySelector(".lt-file__also")) {
        const also = document.createElement("span");
        also.className = "lt-file__also";
        also.innerHTML = line.tag;
        file.append(also);
      }
    }
    far();
    if (!line.end) return;
    ended = true;
    if (line.end === "done") {
      bar("idle");
      status.textContent = line.said ?? `Looked inside ${many(of)} documents.`;
      if (line.none) page.querySelector(".lt-found__none").innerHTML = line.none;
    } else {
      // The server looks for a while at a time.
      held(`Paused after ${many(looked)} of ${many(of)} documents. Resume goes on from there.`);
    }
  };
  const read = async (from) => {
    reading = new AbortController();
    ended = false;
    bar("busy");
    far();
    try {
      const answer = await fetch(`${page.dataset.inside}&from=${from}&found=${found}`, { signal: reading.signal });
      if (!answer.ok || !answer.body) throw new Error(String(answer.status));
      const lines = answer.body.pipeThrough(new TextDecoderStream()).getReader();
      let kept = "";
      for (;;) {
        const { value: text, done } = await lines.read();
        if (done) break;
        kept += text;
        const whole = kept.split("\n");
        kept = whole.pop();
        for (const line of whole) if (line) tell(JSON.parse(line));
      }
      if (!ended) held();
    } catch (error) {
      if (error.name === "AbortError") held();
      else { bar("idle"); status.textContent = "The look inside documents did not finish. Search again to retry."; }
    }
  };
  const stop = () => { if (form.classList.contains("lt-search--busy")) reading?.abort(); };
  form.querySelector(".lt-search__stop").addEventListener("click", stop);
  form.querySelector(".lt-search__resume").addEventListener("click", () => read(looked));
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !event.defaultPrevented && !document.querySelector("dialog[open], :popover-open")) stop();
  });
  addEventListener("pagehide", () => reading?.abort());
  read(0);
})();
