(function () {
  // Theme persistence (light / dark / auto).
  const root = document.documentElement;
  const isPt = (root.getAttribute("lang") || "").toLowerCase().startsWith("pt");
  const savedTheme = localStorage.getItem("sm-theme");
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
      localStorage.setItem("sm-theme", next);
    });
  }

  // Delegated Back/Forward history navigation buttons (essential in app-mode windows).
  document.addEventListener("click", function (e) {
    if (e.target.closest("[data-history-back]")) {
      window.history.back();
    } else if (e.target.closest("[data-history-forward]")) {
      window.history.forward();
    }
  });

  // Delegated confirm buttons for destructive actions (survives in-place DOM updates).
  document.addEventListener("click", function (e) {
    const el = e.target.closest("[data-confirm]");
    if (el && !window.confirm(el.getAttribute("data-confirm"))) {
      e.preventDefault();
      e.stopPropagation();
    }
  });

  // Delegated select-all checkbox for catalog bulk actions.
  document.addEventListener("change", function (e) {
    if (e.target && e.target.id === "sm-select-all") {
      const checked = e.target.checked;
      document.querySelectorAll(".sm-row-check").forEach(function (cb) {
        cb.checked = checked;
      });
    }
  });

  // Delegated copy token button.
  document.addEventListener("click", function (e) {
    const btn = e.target.closest("[data-copy-target]");
    if (!btn) return;
    const target = document.getElementById(btn.getAttribute("data-copy-target"));
    if (target && navigator.clipboard) {
      navigator.clipboard.writeText(target.textContent.trim()).then(function () {
        btn.textContent = isPt ? "Copiado" : "Copied";
      });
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

  function initSortableTables() {
    const tables = document.querySelectorAll("main.container table");
    tables.forEach(function (table, tableIdx) {
      const thead = table.querySelector("thead");
      const tbody = table.querySelector("tbody");
      if (!thead || !tbody) return;
      const bodyRows = tbody.querySelectorAll("tr");
      if (bodyRows.length === 1 && bodyRows[0].querySelector("td[colspan]")) return;

      const ths = thead.querySelectorAll("th");
      ths.forEach(function (th, colIdx) {
        if (th.hasAttribute("data-nosort") || th.querySelector("input[type='checkbox']")) return;
        const label = (th.textContent || "").trim();
        if (!label) return;
        th.classList.add("th-sort");
        th.setAttribute("aria-sort", "none");
        th.setAttribute("role", "button");
        th.setAttribute("tabindex", "0");
        th.title = isPt ? "Clique para ordenar (asc/desc)" : "Click to sort (asc/desc)";

        function toggleSort() {
          const cur = th.getAttribute("aria-sort");
          const nextDir = cur === "ascending" ? "desc" : "asc";
          applyTableSort(table, tableIdx, colIdx, nextDir, true);
        }
        th.addEventListener("click", toggleSort);
        th.addEventListener("keydown", function (e) {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            toggleSort();
          }
        });
      });

      try {
        const saved = sessionStorage.getItem(sortKeyForTable(tableIdx));
        if (saved) {
          const parsed = JSON.parse(saved);
          if (parsed && typeof parsed.col === "number" && (parsed.dir === "asc" || parsed.dir === "desc")) {
            if (ths[parsed.col] && ths[parsed.col].classList.contains("th-sort")) {
              applyTableSort(table, tableIdx, parsed.col, parsed.dir, false);
            }
          }
        }
      } catch (_err) {
        // Ignore malformed sessionStorage state.
      }
    });
  }

  initSortableTables();

  // In-place AJAX submit for inline toggles/delivery/group/plan actions so scroll position stays put.
  const INLINE_ACTION_RE =
    /^\/(?:artifact\/[^/]+\/[^/]+\/(?:delivery|toggle)|groups\/[^/]+\/(?:delivery|toggle|delete)|catalog\/bulk|advisor\/apply-unused|projects\/[^/]+\/delete|judge\/plans\/[^/]+\/(?:apply|dismiss|rollback))$/;

  document.addEventListener("submit", async function (e) {
    const form = e.target;
    if (!(form instanceof HTMLFormElement)) return;
    if ((form.getAttribute("method") || "get").toLowerCase() !== "post") return;
    let actionPath = "";
    try {
      actionPath = new URL(form.action, window.location.href).pathname;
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
      const resp = await fetch(form.action, {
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
      curMain.innerHTML = newMain.innerHTML;

      // Restore any checked bulk-selection checkboxes that still exist.
      if (checkedIds.size > 0 && actionPath !== "/catalog/bulk") {
        curMain.querySelectorAll(".sm-row-check").forEach(function (cb) {
          if (checkedIds.has(cb.value)) cb.checked = true;
        });
      }

      initSortableTables();
      window.scrollTo({ left: scrollX, top: scrollY, behavior: "instant" });
      requestAnimationFrame(function () {
        window.scrollTo({ left: scrollX, top: scrollY, behavior: "instant" });
      });
      showToast(isPt ? "Atualizado" : "Updated", false);
    } catch (_err) {
      if (submitter) {
        submitter.disabled = false;
        submitter.classList.remove("is-busy");
      }
      form.submit();
    }
  });

  // Practical code editor wiring.
  const editor = document.getElementById("sm-editor");
  const gutter = document.getElementById("sm-gutter");
  const preview = document.getElementById("sm-preview");
  const form = document.getElementById("sm-editor-form");
  const findBar = document.getElementById("sm-find-bar");
  const findInput = document.getElementById("sm-find-input");
  const findNextBtn = document.getElementById("sm-find-next");
  const findCloseBtn = document.getElementById("sm-find-close");
  const btnPreview = document.getElementById("sm-btn-preview");
  const statsOut = document.getElementById("sm-editor-stats");

  function updateGutterAndStats() {
    if (!editor) return;
    const text = editor.value;
    const lines = text.split("\n").length;
    if (gutter) {
      let nums = "";
      for (let i = 1; i <= lines; i++) nums += i + "\n";
      gutter.textContent = nums;
      gutter.scrollTop = editor.scrollTop;
    }
    if (statsOut) {
      const words = text.trim() ? text.trim().split(/\s+/).length : 0;
      const approxTok = Math.max(Math.ceil(text.length / 4), Math.ceil(words * 1.3));
      statsOut.textContent = isPt
        ? lines + " linhas, " + words + " palavras, ~" + approxTok + " tok"
        : lines + " lines, " + words + " words, ~" + approxTok + " tok";
    }
  }

  const previewStatus = document.getElementById("sm-preview-status");
  const expectedScroll = new WeakMap();
  let positions = [];
  let timer, pending, queued, layoutFrame;

  function measureBlocks() {
    const maxCode = editor.scrollHeight - editor.clientHeight;
    const maxView = preview.scrollHeight - preview.clientHeight;
    positions = [[0, 0]];
    if (maxCode <= 0 || maxView <= 0) return;
    const style = getComputedStyle(editor);
    const height = parseFloat(style.lineHeight);
    const top = preview.getBoundingClientRect().top - preview.scrollTop + preview.clientTop;
    // Align the reading area, leaving context above the current paragraph.
    const codeContext = editor.clientHeight / 3;
    const viewContext = preview.clientHeight / 3;
    for (const marker of preview.querySelectorAll(":scope > [data-sm-line]")) {
      const block = marker.nextElementSibling;
      if (!block) continue;
      const x = Number(marker.dataset.smLine) * height + parseFloat(style.paddingTop) - codeContext;
      const y = block.getBoundingClientRect().top - top - viewContext;
      const last = positions[positions.length - 1];
      if (x > last[0] && y > last[1] && x < maxCode && y < maxView) {
        positions.push([x, y]);
      }
    }
    positions.push([maxCode, maxView]);
  }

  function syncScroll(source, force = false) {
    const y = source.scrollTop;
    const expected = expectedScroll.get(source);
    expectedScroll.delete(source);
    if (!force && Math.abs(y - expected) < 1) return;
    if (positions.length < 2) return;
    const axis = source === editor ? 0 : 1;
    const target = axis ? editor : preview;
    let lo = 0, hi = positions.length - 1;
    while (hi - lo > 1) {
      const mid = (lo + hi) >> 1;
      if (positions[mid][axis] <= y) lo = mid;
      else hi = mid;
    }
    const a = positions[lo], b = positions[hi];
    const ratio = (y - a[axis]) / (b[axis] - a[axis]);
    const next = a[1-axis] + ratio * (b[1-axis] - a[1-axis]);
    if (Math.abs(next - target.scrollTop) < 0.5) return;
    target.scrollTop = next;
    expectedScroll.set(target, target.scrollTop);
  }

  function realign() {
    cancelAnimationFrame(layoutFrame);
    layoutFrame = requestAnimationFrame(() => {
      measureBlocks();
      syncScroll(editor, true);
    });
  }

  async function refreshPreview() {
    if (!editor || !preview) return;
    clearTimeout(timer);
    timer = null;
    // Coalesce edits during a request, so continuous typing cannot starve the preview.
    if (pending) {
      queued = true;
      return;
    }
    pending = true;
    try {
      const resp = await fetch("/api/v1/preview", {
        method: "POST",
        signal: AbortSignal.timeout(8000),
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ content: editor.value }),
      });
      if (!resp.ok) throw new Error();
      const data = await resp.json();
      preview.innerHTML = data.html || "";
      measureBlocks();
      syncScroll(editor, true);
      expectedScroll.set(preview, preview.scrollTop);
      const live = isPt ? "Prévia ao vivo" : "Live preview";
      if (previewStatus.textContent !== live) previewStatus.textContent = live;
    } catch (_err) {
      previewStatus.textContent = isPt ? "Prévia desatualizada" : "Preview out of date";
    } finally {
      pending = false;
      if (queued) {
        queued = false;
        refreshPreview();
      }
    }
  }

  function findNext() {
    if (!editor || !findInput) return;
    const q = findInput.value;
    if (!q) return;
    const hay = editor.value.toLowerCase();
    const needle = q.toLowerCase();
    let idx = hay.indexOf(needle, editor.selectionEnd);
    if (idx === -1) idx = hay.indexOf(needle, 0);
    if (idx !== -1) {
      editor.focus();
      editor.setSelectionRange(idx, idx + q.length);
    }
  }

  if (editor) {
    updateGutterAndStats();
    editor.addEventListener("scroll", function () {
      if (gutter) gutter.scrollTop = editor.scrollTop;
      syncScroll(editor);
    });
    preview.addEventListener("scroll", () => syncScroll(preview));
    preview.addEventListener("load", realign, true);
    const sizes = new ResizeObserver(realign);
    sizes.observe(editor);
    sizes.observe(preview);
    document.fonts.ready.then(realign);
    editor.addEventListener("keydown", function (e) {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "s") {
        e.preventDefault();
        if (form) form.submit();
      } else if (mod && e.key.toLowerCase() === "f") {
        e.preventDefault();
        if (findBar && findInput) {
          findBar.classList.add("open");
          findInput.focus();
          findInput.select();
        }
      } else if (mod && e.key.toLowerCase() === "p") {
        e.preventDefault();
        refreshPreview();
      } else if (e.key === "Tab") {
        e.preventDefault();
        const start = editor.selectionStart;
        const end = editor.selectionEnd;
        editor.value = editor.value.slice(0, start) + "  " + editor.value.slice(end);
        editor.selectionStart = editor.selectionEnd = start + 2;
        editor.dispatchEvent(new Event("input"));
      }
    });
    editor.addEventListener("input", function () {
      updateGutterAndStats();
      if (!timer) timer = setTimeout(refreshPreview, 80);
    });
    refreshPreview();
  }

  if (btnPreview) btnPreview.addEventListener("click", refreshPreview);
  if (findNextBtn) findNextBtn.addEventListener("click", findNext);
  if (findCloseBtn && findBar) {
    findCloseBtn.addEventListener("click", function () {
      findBar.classList.remove("open");
    });
  }
  if (findInput) {
    findInput.addEventListener("keydown", function (e) {
      if (e.key === "Enter") {
        e.preventDefault();
        findNext();
      } else if (e.key === "Escape" && findBar) {
        findBar.classList.remove("open");
        if (editor) editor.focus();
      }
    });
  }
})();
