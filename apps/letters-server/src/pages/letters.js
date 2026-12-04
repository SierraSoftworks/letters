// The server's own behaviour on top of yewi's: a right click on a row of a file table, or the menu key
// with the row's name in focus, opens the row's menu where the pointer is. A row with no menu keeps the
// browser's own. Rows are picked as in a file manager, with Ctrl or Cmd for one more and Shift for a run, and
// what is picked is moved together.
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
  };
  const clear = () => { rows().forEach((row) => pick(row, false)); first = undefined; told(); };
  const moveAll = () => { location.href = bar.dataset.move + picked().map((row) => `&${row.dataset.pick}`).join(""); };
  if (bar) {
    document.addEventListener("click", (event) => {
      const target = event.target instanceof Element ? event.target : undefined;
      if (!target || target.closest("dialog, [popover]") && !target.closest("tr[data-pick] [role^=menuitem]")) return;
      const act = target.closest("[data-picked]")?.dataset.picked;
      if (act === "move") return moveAll();
      if (act === "clear") return clear();
      const row = target.closest("tr[data-pick]");
      // To move one of several picked rows from its menu moves them all.
      if (row && target.closest("a[href*='ask=move']") && row.classList.contains(PICKED) && picked().length > 1) {
        event.preventDefault();
        return moveAll();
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
    // Shift held over the rows picks a run of them, not the text between two places.
    document.addEventListener("mousedown", (event) => {
      if (event.shiftKey && event.target instanceof Element && event.target.closest("tr[data-pick]")) event.preventDefault();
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
