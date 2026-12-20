(function () {
  const editor = document.getElementById("sm-editor");
  const preview = document.getElementById("sm-preview");
  const btnPreview = document.getElementById("sm-btn-preview");
  const form = document.getElementById("sm-editor-form");

  if (editor) {
    editor.addEventListener("keydown", function (e) {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        if (form) form.submit();
      } else if (e.key === "Tab") {
        e.preventDefault();
        const start = editor.selectionStart;
        const end = editor.selectionEnd;
        editor.value = editor.value.substring(0, start) + "  " + editor.value.substring(end);
        editor.selectionStart = editor.selectionEnd = start + 2;
      }
    });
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
      // ignore preview errors while typing
    }
  }

  if (btnPreview) {
    btnPreview.addEventListener("click", refreshPreview);
  }
  if (editor && preview) {
    let timer = null;
    editor.addEventListener("input", function () {
      clearTimeout(timer);
      timer = setTimeout(refreshPreview, 450);
    });
    refreshPreview();
  }
})();
