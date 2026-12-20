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

  // Confirm buttons for destructive actions.
  document.querySelectorAll("[data-confirm]").forEach(function (el) {
    el.addEventListener("click", function (e) {
      if (!window.confirm(el.getAttribute("data-confirm"))) {
        e.preventDefault();
      }
    });
  });

  // Select-all checkbox for catalog bulk actions.
  const selAll = document.getElementById("sm-select-all");
  if (selAll) {
    selAll.addEventListener("change", function () {
      document.querySelectorAll(".sm-row-check").forEach(function (cb) {
        cb.checked = selAll.checked;
      });
    });
  }

  // Copy token button.
  document.querySelectorAll("[data-copy-target]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      const target = document.getElementById(btn.getAttribute("data-copy-target"));
      if (target && navigator.clipboard) {
        navigator.clipboard.writeText(target.textContent.trim()).then(function () {
          btn.textContent = isPt ? "Copiado" : "Copied";
        });
      }
    });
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

  async function refreshPreview() {
    if (!editor || !preview) return;
    try {
      const resp = await fetch("/api/v1/preview", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ content: editor.value }),
      });
      if (resp.ok) {
        const data = await resp.json();
        preview.innerHTML = data.html || "";
      }
    } catch (_err) {
      // Ignore transient preview errors while typing.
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
    });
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
        updateGutterAndStats();
      }
    });
    let timer = null;
    editor.addEventListener("input", function () {
      updateGutterAndStats();
      clearTimeout(timer);
      timer = setTimeout(refreshPreview, 400);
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
