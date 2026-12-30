(function () {
  const editor = document.getElementById("sm-editor");
  if (!editor) return;

  const isPt = document.documentElement.lang.toLowerCase().startsWith("pt");
  const gutter = document.getElementById("sm-gutter");
  const preview = document.getElementById("sm-preview");
  const findBar = document.getElementById("sm-find-bar");
  const findInput = document.getElementById("sm-find-input");
  const findStatus = document.getElementById("sm-find-status");
  const findButton = document.getElementById("sm-btn-find");
  const stats = document.getElementById("sm-editor-stats");
  const unsaved = document.getElementById("sm-unsaved");
  const save = document.getElementById("sm-save");
  const saveStatus = document.getElementById("sm-save-status");
  const tabList = document.getElementById("sm-editor-tabs");
  const editTab = document.getElementById("sm-tab-edit");
  const previewTab = document.getElementById("sm-tab-preview");
  const compact = window.matchMedia("(max-width: 640px)");
  let lineCount = 0;

  // Keep both panels measurable so scroll mapping works even in the inactive tab.
  function selectTab(selected) {
    for (const tab of [editTab, previewTab]) {
      const panel = document.getElementById(tab.getAttribute("aria-controls"));
      const active = tab === selected;
      tab.tabIndex = active ? 0 : -1;
      tab.setAttribute("aria-selected", String(active));
      panel.inert = compact.matches && !active;
      if (compact.matches) {
        panel.setAttribute("role", "tabpanel");
        panel.setAttribute("aria-labelledby", tab.id);
      } else {
        panel.removeAttribute("role");
        panel.removeAttribute("aria-labelledby");
      }
    }
  }

  function setLayout() {
    const active = document.activeElement;
    const previewFocused = active.closest("#sm-preview-panel") || active === previewTab;
    if (!compact.matches && tabList.contains(active)) {
      (previewFocused ? preview : editor).focus({preventScroll: true});
    }
    tabList.hidden = !compact.matches;
    selectTab(previewFocused ? previewTab : editTab);
  }

  tabList.addEventListener("click", event => {
    if (event.target.matches('[role="tab"]')) selectTab(event.target);
  });
  tabList.addEventListener("keydown", event => {
    let next;
    if (event.key === "Home") next = editTab;
    else if (event.key === "End") next = previewTab;
    else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      next = event.target === editTab ? previewTab : editTab;
    } else return;
    event.preventDefault();
    selectTab(next);
    next.focus();
  });
  compact.addEventListener("change", setLayout);
  setLayout();

  function markOverflow() {
    editor.toggleAttribute("data-more-left", editor.scrollLeft > 1);
    editor.toggleAttribute("data-more-right", editor.scrollWidth - editor.clientWidth - editor.scrollLeft > 1);
  }

  function updateGutterAndStats() {
    const text = editor.value;
    const lines = text.split("\n").length;
    if (lines !== lineCount) {
      lineCount = lines;
      gutter.textContent = Array.from({ length: lines }, (_, i) => i + 1).join("\n") + "\n";
      gutter.scrollTop = editor.scrollTop;
    }
    const words = text.trim() ? text.trim().split(/\s+/).length : 0;
    const approx = Math.max(Math.ceil(text.length / 4), Math.ceil(words * 1.3));
    const line = isPt ? "linha" : "line";
    const word = isPt ? "palavra" : "word";
    stats.textContent = lines + " " + line + (lines === 1 ? "" : "s") + " · " +
      words + " " + word + (words === 1 ? "" : "s") + " · ~" + approx + (approx === 1 ? " token" : " tokens");
    unsaved.hidden = text === editor.defaultValue;
    save.classList.toggle("btn-primary", !unsaved.hidden);
    markOverflow();
    if (unsaved.hidden) window.removeEventListener("beforeunload", protectDraft);
    else window.addEventListener("beforeunload", protectDraft);
  }

  const previewStatus = document.getElementById("sm-preview-status");
  const expectedScroll = new WeakMap();
  let positions = [];
  let timer, pending, queued, layoutFrame;

  function measureBlocks() {
    markOverflow();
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
      delete previewStatus.dataset.stale;
      const live = isPt ? "Prévia ao vivo" : "Live preview";
      if (previewStatus.textContent !== live) previewStatus.textContent = live;
    } catch (_err) {
      previewStatus.dataset.stale = "";
      previewStatus.textContent = isPt ? "Prévia desatualizada" : "Preview out of date";
    } finally {
      pending = false;
      if (queued) {
        queued = false;
        refreshPreview();
      }
    }
  }

  function toggleFind(open) {
    findBar.hidden = !open;
    findButton.setAttribute("aria-expanded", String(open));
    findStatus.textContent = "";
    if (open) {
      findInput.focus();
      findInput.select();
    } else {
      editor.focus();
    }
  }

  function findNext() {
    const needle = findInput.value.toLowerCase();
    if (!needle) return findInput.focus();
    const text = editor.value.toLowerCase();
    let match = text.indexOf(needle, editor.selectionEnd);
    if (match < 0) match = text.indexOf(needle);
    if (match < 0) {
      findStatus.textContent = isPt ? "Não encontrado" : "No match";
      findInput.focus();
      return;
    }
    findStatus.textContent = "";
    editor.focus();
    editor.setSelectionRange(match, match + needle.length);
    const line = text.slice(0, match).split("\n").length - 1;
    editor.scrollTop = line * parseFloat(getComputedStyle(editor).lineHeight) - editor.clientHeight / 3;
  }

  findButton.addEventListener("click", () => toggleFind(true));
  document.getElementById("sm-find-next").addEventListener("click", findNext);
  document.getElementById("sm-find-close").addEventListener("click", () => toggleFind(false));
  document.getElementById("sm-btn-preview").addEventListener("click", refreshPreview);
  findInput.addEventListener("input", () => { findStatus.textContent = ""; });
  findBar.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && e.target === findInput) {
      e.preventDefault();
      findNext();
    } else if (e.key === "Escape") {
      e.preventDefault();
      toggleFind(false);
    }
  });

  editor.addEventListener("keydown", (e) => {
    const mod = e.ctrlKey || e.metaKey;
    if (mod && e.key.toLowerCase() === "s") {
      e.preventDefault();
      editor.form.requestSubmit();
    } else if (mod && e.key.toLowerCase() === "f") {
      e.preventDefault();
      toggleFind(true);
    } else if (mod && e.key.toLowerCase() === "p") {
      e.preventDefault();
      refreshPreview();
      if (compact.matches) {
        selectTab(previewTab);
        preview.focus();
      }
    } else if (e.key === "Escape") {
      if (!findBar.hidden) toggleFind(false);
      else {
        if (compact.matches) selectTab(previewTab);
        preview.focus();
      }
    } else if (e.key === "Tab" && !e.shiftKey && !mod && !e.altKey) {
      e.preventDefault();
      editor.setRangeText("  ", editor.selectionStart, editor.selectionEnd, "end");
      editor.dispatchEvent(new Event("input"));
    }
  });

  // Keep the working copy in the page while the server writes. A login redirect
  // or failed response must never discard edits or count as a successful save.
  editor.form.addEventListener("submit", async event => {
    event.preventDefault();
    if (save.disabled) return;
    save.disabled = true;
    const submitted = editor.value;
    try {
      const response = await fetch(editor.form.action, {
        method: "POST",
        body: new URLSearchParams(new FormData(editor.form)),
        signal: AbortSignal.timeout(30000),
      });
      const url = new URL(response.url);
      if (url.pathname === "/login") {
        const link = document.createElement("a");
        link.href = "/login";
        link.target = "_blank";
        link.rel = "noopener";
        link.textContent = isPt ? "Entrar em outra aba" : "Sign in in another tab";
        saveStatus.replaceChildren(isPt
          ? "Sessão expirada. Entre e tente salvar novamente."
          : "Session expired. Sign in and try saving again.", link);
        saveStatus.classList.add("notice-warn");
        return;
      }
      if (!response.ok || url.searchParams.get("saved") !== "1") throw new Error();
      const page = new DOMParser().parseFromString(await response.text(), "text/html");
      const revisions = page.querySelector(".revision-history");
      const metadata = page.querySelector("#sm-properties .editor-meta");
      const license = page.getElementById("sm-license");
      const file = page.querySelector('#sm-editor-form input[name="file"]');
      if (!revisions || !metadata || !license || file?.value !== editor.form.elements.file.value ||
          page.querySelector("#sm-editor")?.value !== submitted) throw new Error();

      // Edits made during the request remain dirty and keep their navigation guard.
      editor.defaultValue = submitted;
      updateGutterAndStats();
      // SKILL.md can update the license. Preserve independent edits in Properties.
      const currentLicense = document.getElementById("sm-license");
      if (currentLicense.value === currentLicense.defaultValue) currentLicense.value = license.value;
      currentLicense.defaultValue = license.value;
      document.querySelector("#sm-properties .editor-meta").replaceWith(metadata);
      document.querySelector(".revision-history").replaceWith(revisions);
      document.dispatchEvent(new Event("sm:history-updated"));
      saveStatus.classList.remove("notice-warn");
      saveStatus.textContent = unsaved.hidden
        ? (isPt ? "Arquivo salvo." : "File saved.")
        : (isPt ? "Versão salva. Há novas alterações." : "Version saved. New edits are still unsaved.");
    } catch {
      saveStatus.classList.add("notice-warn");
      saveStatus.textContent = isPt
        ? "Não foi possível confirmar a gravação. Seu texto continua no editor."
        : "Could not confirm the save. Your text is still in the editor.";
    } finally {
      save.disabled = false;
      saveStatus.hidden = false;
    }
  });

  // Cover reloads and history as well as links, without a second prompt after confirmation.
  function protectDraft(event) {
    event.preventDefault();
    event.returnValue = true;
  }
  document.addEventListener("submit", event => {
    if (!event.defaultPrevented && event.submitter?.hasAttribute("data-confirm")) {
      window.removeEventListener("beforeunload", protectDraft);
    }
  });

  editor.addEventListener("scroll", () => {
    markOverflow();
    gutter.scrollTop = editor.scrollTop;
    syncScroll(editor);
  });
  preview.addEventListener("scroll", () => syncScroll(preview));
  preview.addEventListener("load", realign, true);
  const sizes = new ResizeObserver(realign);
  sizes.observe(editor);
  sizes.observe(preview);
  document.fonts.ready.then(realign);
  editor.addEventListener("input", () => {
    if (!saveStatus.classList.contains("notice-warn")) saveStatus.hidden = true;
    updateGutterAndStats();
    if (!timer) timer = setTimeout(refreshPreview, 80);
  });
  updateGutterAndStats();
  refreshPreview();
})();
