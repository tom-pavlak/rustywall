(() => {
    const main = document.querySelector(".settings-content");
    const dialog = document.querySelector(".settings-confirm");
    const description = dialog.querySelector("p");
    const confirmButton = dialog.querySelector('[value="confirm"]');
    const dirty = new Set();
    let submitting = false;
    let leaving = false;
    let disabled = [];

    const toast = main.querySelector(".settings-toast");
    if (toast) {
        setTimeout(() => { toast.hidden = true; }, 4200);
        const url = new URL(location.href);
        url.searchParams.delete("saved");
        history.replaceState(history.state, "", url);
    }

    function setDirty(form, changed) {
        form.toggleAttribute("data-dirty", changed);
        if (changed) dirty.add(form);
        else dirty.delete(form);
        const note = form.querySelector(".settings-dirty-note");
        if (note) note.hidden = !changed;
        const cancel = form.querySelector("[data-settings-reset]");
        if (cancel) cancel.hidden = !changed;
    }

    function closeEditor(editor) {
        editor.open = false;
        editor.querySelector("summary").focus();
    }

    for (const cancel of main.querySelectorAll("[data-close-editor]")) {
        cancel.hidden = false;
        cancel.addEventListener("click", () => closeEditor(cancel.closest("details")));
    }

    for (const form of main.querySelectorAll('form[method="post"]')) {
        if (!form.querySelector('input:not([type="hidden"]), select, textarea')) continue;
        const actions = Array.from(form.querySelectorAll('button[type="submit"]'))
            .find(button => !button.formNoValidate)?.parentElement;
        if (!actions) continue;

        const editor = form.closest("details.settings-disclosure");
        const cancel = document.createElement("button");
        cancel.type = "button";
        cancel.textContent = "Cancel";
        if (!editor) {
            cancel.dataset.settingsReset = "";
            cancel.hidden = true;
        }
        cancel.addEventListener("click", () => {
            form.reset();
            form.querySelectorAll("input, select").forEach(field => {
                if (field.type !== "hidden") {
                    field.dispatchEvent(new Event("input", { bubbles: true }));
                    field.dispatchEvent(new Event("change"));
                }
            });
            form.querySelector(".settings-submission-error")?.remove();
            setDirty(form, false);
            if (editor) {
                closeEditor(editor);
            } else {
                actions.querySelector('button[type="submit"]').focus();
            }
        });
        actions.insertBefore(cancel, actions.firstElementChild?.nextElementSibling ?? null);

        const note = document.createElement("span");
        note.className = "settings-dirty-note";
        note.textContent = "Unsaved changes";
        note.hidden = true;
        actions.classList.add("settings-actions");
        actions.append(note);

        const markChanged = () => setDirty(form, true);
        form.addEventListener("input", markChanged);
        form.addEventListener("change", markChanged);
        form.addEventListener("settingschange", event => setDirty(form, event.detail ?? true));
    }

    main.addEventListener("input", ({ target }) => {
        const swatch = target.closest(".settings-color-control");
        if (swatch) swatch.style.setProperty("--swatch", target.value);
    });

    window.addEventListener("beforeunload", event => {
        if (leaving || !dirty.size) return;
        event.preventDefault();
        event.returnValue = true;
    });

    function ask(message, label, destructive) {
        if (!dialog.showModal) return Promise.resolve(window.confirm(message));
        description.textContent = message;
        confirmButton.textContent = label;
        confirmButton.className = destructive ? "settings-destructive" : "settings-primary";
        dialog.returnValue = "cancel";
        return new Promise(resolve => {
            dialog.addEventListener("close", () => resolve(dialog.returnValue === "confirm"), { once: true });
            dialog.showModal();
        });
    }

    function showError(form, message) {
        let error = form.querySelector(".settings-submission-error");
        if (!error) {
            error = document.createElement("p");
            error.className = "settings-message settings-error settings-submission-error";
            error.setAttribute("role", "alert");
            error.tabIndex = -1;
            form.prepend(error);
        }
        error.textContent = message;
        error.focus();
    }

    main.addEventListener("submit", async event => {
        const form = event.target;
        if (form.method !== "post") return;
        event.preventDefault();
        if (submitting) return;
        submitting = true;

        const submitter = event.submitter;
        const destructive = submitter?.dataset.confirm;
        const anotherDraft = [...dirty].some(draft => draft !== form);
        const action = new URL(form.getAttribute("action"), document.baseURI);
        try {
            if (destructive && !await ask(destructive, submitter.textContent.trim(), true)) return;
            if (anotherDraft && !await ask(
                "Other editors have unsaved changes. Continuing will discard those changes.",
                "Continue",
                false
            )) return;

            // OAuth requires top-level browser navigation.
            if (action.pathname === "/settings/google/connect") {
                leaving = true;
                HTMLFormElement.prototype.submit.call(form);
                return;
            }

            const fields = new FormData(form);
            if (submitter?.name) fields.append(submitter.name, submitter.value);
            disabled = [...form.querySelectorAll("button:enabled")];
            disabled.forEach(button => { button.disabled = true; });
            form.setAttribute("aria-busy", "true");
            const response = await fetch(action, { method: "POST", body: new URLSearchParams(fields) });
            if (response.ok && response.redirected) {
                leaving = true;
                const next = new URL(response.url);
                const current = new URL(location.href);
                if (!next.hash) {
                    const panel = form.closest(".settings-section");
                    const currentAnchor = document.getElementById(current.hash.slice(1));
                    next.hash = panel.contains(currentAnchor) ? current.hash : panel.id;
                }
                if (next.pathname === current.pathname && next.search === current.search) {
                    history.replaceState(history.state, "", next);
                    location.reload();
                } else {
                    location.assign(next);
                }
                return;
            }

            const result = new DOMParser().parseFromString(await response.text(), "text/html");
            const explanation = result.querySelector(".settings-error")?.textContent.trim();
            showError(form, explanation || "Could not save this change. Try again.");
        } catch {
            if (!leaving) showError(form, "Could not confirm this change. Check the connection and try again.");
        } finally {
            if (!leaving) {
                disabled.forEach(button => { button.disabled = false; });
                disabled = [];
                form.removeAttribute("aria-busy");
                submitting = false;
            }
        }
    });

    window.addEventListener("pageshow", event => {
        if (!event.persisted) return;
        leaving = submitting = false;
        disabled.forEach(button => { button.disabled = false; });
        disabled = [];
        main.querySelectorAll('form[aria-busy="true"]').forEach(form => form.removeAttribute("aria-busy"));
    });
})();
