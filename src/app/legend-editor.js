(() => {
    const editor = document.getElementById("legend-editor");
    const mode = document.getElementById("legend-mode");
    const enabled = document.getElementById("show-calendar-legend");
    const form = editor.closest("form");
    const announceChange = () => {
        const changed = initialValues !== formValues();
        form.dispatchEvent(new CustomEvent("settingschange", { detail: changed }));
        return changed;
    };
    const rows = editor.querySelector(".legend-editor-rows");
    const add = editor.querySelector("[data-add-legend]");
    const template = editor.querySelector("template");
    const note = editor.querySelector("[data-legend-note]");
    const formValues = () => new URLSearchParams(new FormData(form)).toString();
    const savedRows = Array.from(rows.children, row => row.cloneNode(true));
    form.addEventListener("reset", () => {
        rows.replaceChildren(...savedRows.map(row => row.cloneNode(true)));
        note.hidden = true;
        queueMicrotask(visibility);
    });

    function visibility() {
        editor.hidden = editor.disabled = !enabled.checked || mode.value !== "custom";
    }

    function update(row) {
        row.querySelector("[data-legend-label]").textContent =
            row.querySelector('input[type="text"]').value.trim() || "New legend entry";
        row.querySelector("[data-legend-swatch]").style.setProperty(
            "--swatch", row.querySelector('input[type="color"]').value
        );
    }

    mode.addEventListener("change", visibility);
    enabled.addEventListener("change", visibility);
    rows.addEventListener("input", ({ target }) => {
        const row = target.closest(".legend-editor-row");
        if (row) update(row);
    });
    visibility();

    add.addEventListener("click", () => {
        const row = template.content.firstElementChild.cloneNode(true);
        const existingDraft = rows.querySelector("[data-stage-legend]");
        if (existingDraft) {
            const existing = existingDraft.closest("details");
            existing.open = true;
            existing.querySelector('input[type="text"]').focus();
            return;
        }
        rows.append(row);
        row.open = true;
        update(row);
        announceChange();
        row.querySelector('input[type="text"]').focus();
    });

    rows.addEventListener("click", event => {
        const swatch = event.target.closest("[data-event-color]");
        if (swatch) {
            const row = swatch.closest(".legend-editor-row");
            const color = row.querySelector('input[type="color"]');
            color.value = swatch.dataset.eventColor;
            color.dispatchEvent(new Event("input", { bubbles: true }));
            const palette = swatch.closest("details");
            palette.open = false;
            palette.querySelector("summary").focus();
            return;
        }
        const stage = event.target.closest("[data-stage-legend]");
        if (stage) {
            const row = stage.closest(".legend-editor-row");
            if (!row.querySelector('input[type="text"]').reportValidity()) return;
            row.querySelector("[data-remove-legend]").hidden = false;
            row.querySelector("[data-cancel-legend]").remove();
            stage.remove();
            row.open = false;
            note.hidden = false;
            row.querySelector("summary").focus();
            return;
        }
        const remove = event.target.closest("[data-remove-legend], [data-cancel-legend]");
        if (!remove) return;
        const row = remove.closest(".legend-editor-row");
        const neighbor = row.nextElementSibling ?? row.previousElementSibling;
        row.remove();
        const changed = announceChange();
        const canceled = remove.matches("[data-cancel-legend]");
        if (!changed || !canceled) note.hidden = !changed;
        (canceled ? add : neighbor?.querySelector("summary") ?? add).focus();
    });

    form.addEventListener("formdata", ({ formData }) => {
        if (editor.disabled) return;
        const entries = Array.from(rows.children, row => ({
            label: row.querySelector('input[type="text"]').value,
            color: row.querySelector('input[type="color"]').value,
        }));
        formData.set("legend_entries", JSON.stringify(entries));
    });
    const initialValues = formValues();
})();
