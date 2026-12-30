(function () {
  // Theme persistence (light / dark / auto).
  const root = document.documentElement;
  const isPt = (root.getAttribute("lang") || "").toLowerCase().startsWith("pt");
  let savedTheme;
  try { savedTheme = localStorage.getItem("sm-theme"); } catch { /* Optional preference. */ }
  if (savedTheme === "light" || savedTheme === "dark") {
    root.setAttribute("data-theme", savedTheme);
  }
  const themeBtn = document.getElementById("sm-theme-toggle");
  if (themeBtn) {
    themeBtn.addEventListener("click", function () {
      const cur = root.getAttribute("data-theme");
      const sysDark = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
      const effective = cur || (sysDark ? "dark" : "light");
      const next = effective === "dark" ? "light" : "dark";
      root.setAttribute("data-theme", next);
      try { localStorage.setItem("sm-theme", next); } catch { /* Session only. */ }
    });
  }

  const navToggle = document.querySelector(".nav-toggle");
  const nav = document.getElementById("sm-nav");
  function closeMenusExcept(target) {
    for (const menu of document.querySelectorAll("details.menu[open]")) {
      if (!menu.contains(target)) menu.open = false;
    }
    if (nav && !nav.contains(target) && !navToggle.contains(target)) {
      navToggle.setAttribute("aria-expanded", "false");
    }
  }

  navToggle?.addEventListener("click", () => {
    const next = navToggle.getAttribute("aria-expanded") !== "true";
    navToggle.setAttribute("aria-expanded", String(next));
  });
  // Let a pointer click land before collapsing a sibling that would move its target.
  // Mouse clicks on buttons in WebKit may focus a different ancestor.
  let keyboardNavigation = false;
  document.addEventListener("pointerdown", () => { keyboardNavigation = false; }, true);
  document.addEventListener("keydown", event => { keyboardNavigation = event.key === "Tab"; }, true);
  document.addEventListener("focusin", event => {
    if (keyboardNavigation) closeMenusExcept(event.target);
  });
  document.addEventListener("click", event => {
    const target = event.target;
    closeMenusExcept(target);
    if (target.closest("[data-history-back]")) history.back();
    if (target.closest("[data-history-forward]")) history.forward();
    const open = target.closest("button[data-dialog]");
    if (open) {
      const dialog = document.getElementById(open.dataset.dialog);
      const menu = open.closest("details.menu");
      if (menu) {
        menu.open = false;
        menu.querySelector("summary").focus();
      }
      dialog?.showModal();
    }
    if (target.closest("[data-close-dialog]")) target.closest("dialog")?.close();
    const confirm = target.closest("[data-confirm]");
    if (confirm && !window.confirm(confirm.dataset.confirm)) {
      event.preventDefault();
      event.stopPropagation();
    }
    if (target.closest("[data-clear-selection]")) {
      document.querySelectorAll(".sm-row-check").forEach(box => { box.checked = false; });
      syncSelection();
      document.getElementById("sm-select-all")?.focus({preventScroll: true});
    }
  });

  document.addEventListener("keydown", event => {
    if (event.defaultPrevented || event.ctrlKey || event.altKey || event.metaKey) return;
    if (event.key === "Escape") {
      const menu = document.querySelector("details.menu[open]");
      if (menu) {
        event.preventDefault();
        menu.open = false;
        menu.querySelector("summary").focus();
      } else if (navToggle?.getAttribute("aria-expanded") === "true") {
        navToggle.setAttribute("aria-expanded", "false");
        navToggle.focus();
      }
    }
    if (event.key === "/" && !event.target.closest("input:not([type=checkbox], [type=radio]), textarea, select, [contenteditable], dialog")) {
      const search = document.querySelector("main .search-box input");
      if (search) {
        event.preventDefault();
        search.focus();
        search.select();
      }
    }
  });

  document.addEventListener("click", event => {
    const toggle = event.target.closest(".filter-switch, .expand-usage");
    if (toggle) {
      const open = toggle.getAttribute("aria-expanded") === "true";
      toggle.setAttribute("aria-expanded", String(!open));
    }
    const clear = event.target.closest(".search-clear");
    if (clear) {
      const search = clear.form.elements.q;
      search.value = "";
      search.focus();
      if (search.defaultValue) clear.form.requestSubmit();
    }
  });

  // Desktop filters apply directly. On mobile, allow several changes in one disclosure.
  document.addEventListener("change", event => {
    const select = event.target.closest("#catalog-options select");
    if (select && matchMedia("(min-width: 721px)").matches) select.form.requestSubmit();
  });
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape" || !event.target.closest("#catalog-options")) return;
    const toggle = document.querySelector(".filter-switch[aria-expanded=true]");
    if (toggle) {
      toggle.setAttribute("aria-expanded", "false");
      toggle.focus();
    }
  });

  // Keep an action menu reachable on the last visible row of a long list.
  document.addEventListener("toggle", event => {
    const menu = event.target;
    if (!menu.matches("details.action-menu[open]")) return;
    const rect = menu.getBoundingClientRect();
    const height = menu.querySelector(".menu-list").offsetHeight + 12;
    menu.classList.toggle("open-up", rect.bottom + height > innerHeight && rect.top > height + 64);
  }, true);

  function syncSelection() {
    const bulk = document.getElementById("sm-bulk-form");
    const all = document.getElementById("sm-select-all");
    if (!bulk || !all) return;
    const rows = document.querySelectorAll(".sm-row-check");
    const count = document.querySelectorAll(".sm-row-check:checked").length;
    all.checked = count > 0 && count === rows.length;
    all.indeterminate = count > 0 && count < rows.length;
    all.disabled = rows.length === 0;
    bulk.hidden = !count;
    if (count) document.querySelector(".filter-switch")?.setAttribute("aria-expanded","false");
    bulk.querySelector("output").textContent = isPt
      ? count + " de " + rows.length + (count === 1 ? " selecionado" : " selecionados")
      : count + " of " + rows.length + " selected";
    const context = bulk.querySelector(".selection-scope");
    const filters = document.querySelector(".catalog-filters");
    const terms = [filters.elements.q.defaultValue];
    for (const select of filters.querySelectorAll("select")) {
      const current = Array.from(select.options).find(option => option.defaultSelected && option.value);
      if (current) terms.push(current.textContent);
    }
    context.textContent = terms.filter(Boolean).join(" · ");
    const group = bulk.elements.group_id;
    const assigning = bulk.elements.action.value === "add_group";
    group.hidden = group.disabled = !assigning;
    group.required = assigning;
  }
  document.addEventListener("change", event => {
    if (event.target.id === "sm-select-all") {
      document.querySelectorAll(".sm-row-check").forEach(box => { box.checked = event.target.checked; });
    }
    if (event.target.matches("#sm-select-all, .sm-row-check, #sm-bulk-form select")) syncSelection();
  });
  window.addEventListener("pageshow", event => {
    // A history traversal can restore draft form values over a different result set.
    if (event.persisted || performance.getEntriesByType("navigation")[0]?.type === "back_forward") {
      document.querySelector(".catalog-filters")?.reset();
    }
    syncSelection();
  });

  // Match the identifiers shown by the server, including punctuation and spaces.
  function slug(value) {
    return value.replace(/[^a-zA-Z0-9]+/g, "-").replace(/^-|-$/g, "").toLowerCase();
  }

  function replacementWarning(form) {
    if (form.matches('#sm-new-file form')) {
      const path = form.elements.file.value.trim().replaceAll("\\", "/").replace(/\/(?:\.\/|\/)*/g, "/");
      const exists = Array.from(document.querySelectorAll(".file-nav a")).some(a => a.textContent === path);
      if (exists) return isPt
        ? 'O arquivo “' + path + '” já existe. Apagar o conteúdo e criar um arquivo vazio?'
        : '“' + path + '” already exists. Clear its contents and start with an empty file?';
    } else if (form.matches("#org-new-group form")) {
      const id = slug(form.elements.name.value);
      const link = document.querySelector('.org-groups a[href="/catalog?group=' + id + '"]');
      if (link) return isPt
        ? 'Substituir os membros e a descrição do grupo “' + link.textContent + '”?'
        : 'Replace the members and description of the group “' + link.textContent + '”?';
    } else if (form.matches("#org-new-project form")) {
      const value = form.elements.id.value;
      const ids = Array.from(document.querySelectorAll('input[name="id"][readonly]'), el => el.value);
      const id = ids.includes(value) ? value : slug(value);
      if (ids.includes(id)) return isPt
        ? 'Substituir as configurações do projeto “' + id + '”?'
        : 'Replace the settings for project “' + id + '”?';
    } else if (form.matches('form[action="/import/new"]')) {
      // This page does not load the catalog. Explain the existing replacement behavior.
      const id = slug(form.elements.id.value);
      if (id) return isPt
        ? 'Criar “' + id + '” do zero? Se o item já existir com esse tipo, todos os seus arquivos e propriedades serão substituídos.'
        : 'Create “' + id + '” from scratch? This will replace all files and properties of an existing item of the same type.';
    }
    return "";
  }
  document.addEventListener("submit", event => {
    if (event.defaultPrevented) return;
    const warning = replacementWarning(event.target);
    if (warning && !window.confirm(warning)) event.preventDefault();
  });
  if (document.getElementById("sm-new-token")) {
    document.querySelector("a.language")?.setAttribute("data-confirm", isPt
      ? "Guarde o novo token antes de sair. Trocar de idioma agora?"
      : "Save the new token before leaving. Switch languages now?");
  }

  // Delegated copy token button.
  document.addEventListener("click", function (e) {
    const btn = e.target.closest("[data-copy-target]");
    if (!btn) return;
    const target = document.getElementById(btn.getAttribute("data-copy-target"));
    if (target && navigator.clipboard) {
      navigator.clipboard.writeText(target.textContent.trim()).then(function () {
        btn.textContent = isPt ? "Copiado" : "Copied";
      }).catch(() => showToast(isPt ? "Não foi possível copiar." : "Could not copy.", true));
    }
  });

  // Subtle status toast for in-place actions.
  let toastTimer = null;
  function showToast(msg, isError) {
    let el = document.getElementById("sm-toast");
    if (!el) {
      el = document.createElement("div");
      el.id = "sm-toast";
      el.className = "sm-toast";
      el.setAttribute("role", "status");
      el.setAttribute("aria-live", "polite");
      document.body.appendChild(el);
    }
    el.textContent = msg;
    el.classList.toggle("sm-toast-err", !!isError);
    el.classList.add("open");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(function () {
      el.classList.remove("open");
    }, 1800);
  }

  // Client-side sortable tables with asc/desc toggle and per-page persistence.
  function sortKeyForTable(tableIdx) {
    return "sm-sort:" + window.location.pathname + ":" + tableIdx;
  }

  function extractCellValue(td) {
    if (!td) return "";
    if (td.hasAttribute("data-sort-value")) {
      return td.getAttribute("data-sort-value").trim();
    }
    const primary = td.querySelector("strong, a");
    const raw = (primary ? primary.textContent : td.textContent) || "";
    return raw.replace(/\s+/g, " ").trim();
  }

  function parseComparable(raw) {
    if (!raw || raw === "-" || raw === "n/a" || raw.toLowerCase() === "never" || raw.toLowerCase() === "nunca") {
      return { kind: "empty", val: 0 };
    }
    // ISO-like date/time: YYYY-MM-DD or YYYY-MM-DD HH:MM
    if (/^\d{4}-\d{2}-\d{2}/.test(raw)) {
      const ts = Date.parse(raw.replace(" ", "T"));
      if (!Number.isNaN(ts)) return { kind: "num", val: ts };
    }
    // Numeric values: "120", "~120 tok", "12.5%", "rev 4", "1,234"
    const numMatch = raw.match(/^(?:rev\s+|~)?(-?\d[\d.,]*)\s*(?:tok|%|s|ms)?$/i);
    if (numMatch) {
      const normalized = numMatch[1].replace(/,/g, "");
      const num = Number(normalized);
      if (!Number.isNaN(num)) return { kind: "num", val: num };
    }
    return { kind: "text", val: raw.toLowerCase() };
  }

  function applyTableSort(table, tableIdx, colIdx, dir, persist) {
    const tbody = table.querySelector("tbody");
    const thead = table.querySelector("thead");
    if (!tbody || !thead) return;
    const rows = Array.from(tbody.querySelectorAll("tr"));
    if (rows.length <= 1) {
      // Skip empty placeholder rows with colspan.
      if (rows.length === 1 && rows[0].querySelector("td[colspan]")) return;
    }
    rows.sort(function (a, b) {
      const pa = parseComparable(extractCellValue(a.children[colIdx]));
      const pb = parseComparable(extractCellValue(b.children[colIdx]));
      if (pa.kind === "empty" && pb.kind === "empty") return 0;
      if (pa.kind === "empty") return 1;
      if (pb.kind === "empty") return -1;
      let cmp = 0;
      if (pa.kind === "num" && pb.kind === "num") {
        cmp = pa.val - pb.val;
      } else {
        cmp = String(pa.val).localeCompare(String(pb.val), isPt ? "pt-BR" : "en", {
          numeric: true,
          sensitivity: "base",
        });
      }
      return dir === "desc" ? -cmp : cmp;
    });
    rows.forEach(function (r) {
      tbody.appendChild(r);
    });
    thead.querySelectorAll("th").forEach(function (th, idx) {
      if (!th.classList.contains("th-sort")) return;
      if (idx === colIdx) {
        th.setAttribute("aria-sort", dir === "desc" ? "descending" : "ascending");
      } else {
        th.setAttribute("aria-sort", "none");
      }
    });
    if (persist) {
      try {
        sessionStorage.setItem(sortKeyForTable(tableIdx), JSON.stringify({ col: colIdx, dir: dir }));
      } catch (_err) {
        // Ignore storage quota errors.
      }
    }
  }

  // The sync log intentionally uses UTC, unlike local usage and last-seen times.
  function formatLocalTimes() {
    const locale = isPt ? "pt-BR" : "en-US";
    const day = new Intl.DateTimeFormat(locale, isPt ? {dateStyle:"short"} : {dateStyle:"medium"});
    const hour = new Intl.DateTimeFormat(locale, {hour:"2-digit",minute:"2-digit",hourCycle:"h23"});
    const short = new Intl.DateTimeFormat(locale, {day:"2-digit", month:isPt ? "2-digit" : "short"});
    const now = new Date();
    for (const time of document.querySelectorAll("time[data-local]")) {
      const instant = new Date(time.dateTime);
      if (Number.isNaN(instant.getTime())) continue;
      const clock = document.createElement("span");
      clock.textContent = hour.format(instant);
      let date = day.format(instant);
      if (time.closest(".most-used") && instant.getFullYear() === now.getFullYear()) {
        date = instant.toDateString() === now.toDateString() ? (isPt ? "Hoje" : "Today") : short.format(instant);
      }
      time.replaceChildren(date + " ", clock);
    }
  }

  function initSortableTables() {
    formatLocalTimes();
    const tables = document.querySelectorAll("main.container table:not(#sm-preview table)");
    tables.forEach((table, tableIdx) => {
      const columns = table.querySelectorAll("thead th");
      const rows = table.tBodies[0]?.rows;
      if (!columns.length || !rows?.length || rows[0].querySelector("td[colspan]")) return;
      const compact = table.matches(".responsive, [data-mobile-sort]");
      const mobile = document.createElement("select");
      const sortLabel = isPt ? "Ordenar por" : "Sort by";
      mobile.setAttribute("aria-label", sortLabel);
      mobile.add(new Option(sortLabel, ""));
      mobile.options[0].disabled = true;
      const sort = (column, direction, persist) => {
        if (!columns[column]?.classList.contains("th-sort")) return;
        applyTableSort(table, tableIdx, column, direction, persist);
        mobile.value = column + ":" + direction;
      };
      columns.forEach((head, column) => {
        const label = head.textContent.trim();
        if (head.hasAttribute("data-nosort") || head.querySelector("input") || !label) return;
        if (table.classList.contains("responsive")) {
          for (const row of rows) {
            const cell = row.cells[column];
            if (cell) cell.dataset.label = label;
          }
        }
        if (rows.length < 2) return;
        for (const dir of ["asc", "desc"]) {
          const mark = dir === "asc" ? "↑" : "↓";
          mobile.add(new Option(label + " " + mark, column + ":" + dir));
        }
        head.classList.add("th-sort");
        head.setAttribute("aria-sort", "none");
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = label;
        button.className = "sort-label";
        button.title = sortLabel + " " + label;
        head.replaceChildren(button);
        button.addEventListener("click", () => {
          const dir = head.getAttribute("aria-sort") === "ascending" ? "desc" : "asc";
          sort(column, dir, true);
        });
      });
      if (compact && mobile.length > 1) {
        const sorter = document.createElement("div");
        sorter.className = "mobile-sort";
        sorter.append(mobile);
        table.before(sorter);
        mobile.addEventListener("change", () => {
          const [column, dir] = mobile.value.split(":");
          sort(Number(column), dir, true);
        });
      }
      // Reflect the ordering already applied by the server, without re-sorting its results.
      if (table.dataset.order && rows.length > 1) {
        const [column, dir] = table.dataset.order.split(":");
        columns[column].setAttribute("aria-sort", dir === "asc" ? "ascending" : "descending");
        mobile.value = table.dataset.order;
      }
      try {
        const saved = JSON.parse(sessionStorage.getItem(sortKeyForTable(tableIdx)));
        if (saved && Number.isInteger(saved.col) && ["asc", "desc"].includes(saved.dir)) {
          sort(saved.col, saved.dir, false);
        }
      } catch { /* A private browsing session can block local storage. */ }
    });
  }

  initSortableTables();
  document.addEventListener("sm:history-updated", initSortableTables);
  syncSelection();

  // In-place AJAX submit for inline toggles/delivery/group/plan actions so scroll position stays put.
  const INLINE_ACTION_RE =
    /^\/(?:artifact\/[^/]+\/[^/]+\/(?:delivery|toggle)|groups\/[^/]+\/(?:delivery|toggle|delete)|catalog\/bulk|advisor\/apply-unused|projects\/[^/]+\/delete|judge\/plans\/[^/]+\/(?:apply|dismiss|rollback))$/;

  document.addEventListener("submit", async function (e) {
    const form = e.target;
    if (!(form instanceof HTMLFormElement)) return;
    if ((form.getAttribute("method") || "get").toLowerCase() !== "post") return;
    let actionPath = "";
    try {
      actionPath = new URL(form.getAttribute("action"), window.location.href).pathname;
    } catch (_err) {
      return;
    }
    if (!INLINE_ACTION_RE.test(actionPath)) return;
    if (e.defaultPrevented) return;

    e.preventDefault();
    const scrollX = window.scrollX;
    const scrollY = window.scrollY;
    const checkedIds = new Set();
    document.querySelectorAll(".sm-row-check:checked").forEach(function (cb) {
      checkedIds.add(cb.value);
    });
    const submitter = e.submitter || form.querySelector("button[type='submit']");
    if (submitter) {
      submitter.disabled = true;
      submitter.classList.add("is-busy");
    }

    try {
      const fd = new FormData(form);
      const body = new URLSearchParams();
      fd.forEach(function (val, key) {
        if (typeof val === "string") body.append(key, val);
      });
      const resp = await fetch(actionPath, {
        method: "POST",
        headers: {
          "Content-Type": "application/x-www-form-urlencoded",
          "X-Requested-With": "fetch",
        },
        body: body.toString(),
        credentials: "same-origin",
      });
      if (!resp.ok) {
        throw new Error("HTTP " + resp.status);
      }
      const html = await resp.text();
      const doc = new DOMParser().parseFromString(html, "text/html");
      const newMain = doc.querySelector("main.container");
      const curMain = document.querySelector("main.container");
      if (!newMain || !curMain) {
        throw new Error("missing main container");
      }
      const artifact = curMain.querySelector("#sm-artifact-state");
      if (artifact) {
        // Toggling a skill only changes its status. Keep the live editor, selection and draft.
        const updated = newMain.querySelector("#sm-artifact-state");
        if (!updated) throw new Error("Missing artifact state");
        artifact.replaceWith(updated);
        updated.querySelector("summary").focus({preventScroll: true});
      } else {
        curMain.replaceChildren(...newMain.childNodes);
        if (checkedIds.size && actionPath !== "/catalog/bulk") {
          curMain.querySelectorAll(".sm-row-check").forEach(box => { box.checked = checkedIds.has(box.value); });
        }
        initSortableTables();
        syncSelection();
        const updated = Array.from(curMain.querySelectorAll("form")).find(item => item.getAttribute("action") === actionPath);
        const focusTarget = updated?.closest(".menu")?.querySelector("summary") ||
          updated?.querySelector("button[type=submit]") || curMain;
        focusTarget.focus({preventScroll: true});
      }
      window.scrollTo({left: scrollX, top: scrollY, behavior: "instant"});
      showToast(isPt ? "Atualizado" : "Updated", false);
    } catch {
      // A response can fail after the server already applied a change. Never replay a POST.
      if (submitter) {
        submitter.disabled = false;
        submitter.classList.remove("is-busy");
      }
      showToast(isPt ? "Não foi possível confirmar a alteração." : "Could not confirm the change.", true);
    }
  });
})();
