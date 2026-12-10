const householdScreen = (() => {
    const screen = document.querySelector("[data-household-screen]");
    const title = screen.querySelector("[data-household-title]");
    const status = screen.querySelector("[data-household-status]");
    const error = screen.querySelector("[data-household-error]");
    const reload = screen.querySelector("[data-household-reload]");
    const editors = screen.querySelector("[data-household-editors]");
    const pinForm = screen.querySelector("[data-parent-pin]");
    const starsDialog = screen.querySelector("[data-stars-dialog]");
    const starsForm = starsDialog.querySelector("form");
    const starsError = starsDialog.querySelector("[data-stars-error]");
    const starsCards = starsDialog.querySelector("[data-stars-members]");
    const starsFamilyOption = starsForm.querySelector("[data-stars-family-option]");
    const visualViewport = window.visualViewport;
    let request;
    let timer;
    let expiresAt = 0;
    let revision;
    let locking;
    let starMembers;

    const showStarMembers = memberPicker(starsCards, id => selectStarMember(id));

    function selectStarMember(id) {
        starsForm.elements.member.value = showStarMembers(starMembers, id).id;
    }

    function fitStarsDialog() {
        if (!visualViewport) return;
        starsDialog.style.setProperty("--stars-viewport-height", `${visualViewport.height}px`);
        starsDialog.style.setProperty("--stars-viewport-top", `${visualViewport.offsetTop}px`);
    }

    async function openStars(button) {
        if (request || starsDialog.open) return;
        const members = JSON.parse(button.dataset.manageStars);
        starMembers = members;
        starsForm.reset();
        starsFamilyOption.hidden = !("unfinishedFamilyGoal" in button.dataset);
        starsForm.elements.remove_from_family_goal.disabled = starsFamilyOption.hidden;
        starsError.hidden = true;
        selectStarMember(remoteMembers.selected);
        fitStarsDialog();
        starsDialog.showModal();
        try {
            const response = await fetch("/remote/chores", { cache: "no-store", signal: AbortSignal.timeout?.(5000) });
            if (!response.ok) return;
            const view = await response.json();
            if (!starsDialog.open || starMembers !== members || request) return;
            const focused = document.activeElement?.dataset.member;
            const balances = new Map(view.members.map(member => [member.id, member.balance]));
            starMembers = members.map(member => ({ ...member, balance: balances.get(member.id) ?? member.balance }));
            selectStarMember(starsForm.elements.member.value);
            if (focused) [...starsCards.children].find(card => card.dataset.member === focused)?.focus({ preventScroll: true });
        } catch {
            // The editor already supplied a balance snapshot.
        }
    }

    function clearEditors() {
        clearTimeout(timer);
        expiresAt = 0;
        revision = undefined;
        if (starsDialog.open) starsDialog.close();
        editors.replaceChildren();
        editors.hidden = true;
    }

    function showError(message, canReload = false) {
        if (starsDialog.open) {
            if (!canReload) {
                starsError.textContent = message;
                starsError.hidden = false;
                return;
            }
            starsDialog.close();
        }
        error.textContent = message;
        error.hidden = false;
        reload.hidden = !canReload;
    }

    function expire() {
        request?.abort();
        clearEditors();
        pinForm.hidden = false;
        status.textContent = "";
        showError("Parent mode expired. Enter the PIN to unlock it again.");
        if (!document.hidden) pinForm.elements.pin.focus();
    }

    function showEditors(html, response, sentAt, form, submitter) {
        const seconds = response.headers.get("x-parent-session-seconds");
        clearTimeout(timer);
        expiresAt = seconds === null ? 0 : sentAt + Number(seconds) * 1000;
        if (expiresAt && expiresAt <= Date.now()) {
            expire();
            return;
        }
        if (expiresAt) timer = setTimeout(expire, expiresAt - Date.now());

        const previous = form?.closest("details");
        const fromStars = form === starsForm;
        const fromActivity = previous?.classList.contains("remote-household-activity");
        const item = previous && {
            action: submitter?.value,
            id: form.elements.id?.value,
        };
        const documentFragment = new DOMParser().parseFromString(html, "text/html");
        if (fromStars) starsDialog.close();
        editors.replaceChildren(...documentFragment.body.children);
        editors.hidden = false;
        pinForm.hidden = true;
        revision = response.headers.get("etag");
        status.textContent = fromStars
            ? (submitter?.value === "remove_stars" ? "Stars removed." : "Stars awarded.")
            : item ? "Changes saved." : "";
        if (fromStars) {
            (editors.querySelector("[data-manage-stars]") ?? title).focus();
            return;
        }
        if (fromActivity) {
            const activity = editors.querySelector(".remote-household-activity");
            if (activity) {
                activity.open = true;
                activity.querySelector("summary").focus();
                return;
            }
        }
        if (!item) {
            title.focus();
            return;
        }
        const replacement = [...editors.querySelectorAll("form")].find(candidate =>
            item.id && candidate.elements.id?.value === item.id);
        if (replacement) replacement.closest("details").open = true;
        const summary = (replacement ?? [...editors.querySelectorAll(".settings-add form")].find(candidate =>
            candidate.querySelector(`button[value="${CSS.escape(item.action || "")}"]`)))?.closest("details")?.querySelector("summary");
        (summary ?? title).focus();
    }

    async function load(url = "/remote/household", form, submitter) {
        if (request) return;
        const current = new AbortController();
        request = current;
        const timeout = setTimeout(() => current.abort(), 8000);
        const sentAt = Date.now();
        error.hidden = reload.hidden = starsError.hidden = true;
        if (!form) status.textContent = "Loading household…";

        const fields = form && new FormData(form);
        if (form?.classList.contains("reward-editor")) {
            fields.set("eligible", JSON.stringify(fields.getAll("reward_member")));
            fields.delete("reward_member");
        }
        if (form === starsForm && submitter?.value !== "remove_stars") {
            fields.delete("remove_from_family_goal");
        }
        if (fields && submitter?.name) fields.append(submitter.name, submitter.value);
        if (form === pinForm) pinForm.reset();
        const buttons = form ? [...form.querySelectorAll("button:enabled")] : [];
        buttons.forEach(button => { button.disabled = true; });

        try {
            const response = await fetch(url, {
                signal: current.signal,
                cache: "no-store",
                ...(form && {
                    method: "POST",
                    body: new URLSearchParams(fields),
                    headers: revision && form !== pinForm ? { "If-Match": revision } : {},
                }),
            });
            const body = await response.text();
            if (request !== current || screen.hidden) return;
            status.textContent = "";
            if (response.ok) {
                showEditors(body, response, sentAt, form, submitter);
            } else if (response.status === 401) {
                clearEditors();
                pinForm.hidden = false;
                if (form) showError(form === pinForm ? body : "Enter the parent PIN to continue.");
                // Keep the keypad closed until the user is ready to enter a PIN.
                if (form) pinForm.elements.pin.focus();
                else title.focus();
            } else {
                if (response.status === 404) {
                    clearEditors();
                    pinForm.hidden = true;
                }
                const reloadable = response.status === 412 || response.status === 409 || response.status >= 500;
                showError(response.status >= 500 ? "The change could not be confirmed." : body, reloadable);
            }
        } catch {
            if (request === current && !screen.hidden) {
                status.textContent = "";
                if (form === starsForm) showError("Could not confirm the change. Try again.");
                else showError("Could not reach household management. Try again.", true);
            }
        } finally {
            clearTimeout(timeout);
            buttons.forEach(button => { button.disabled = false; });
            if (request === current) request = undefined;
        }
    }

    screen.addEventListener("submit", event => {
        const form = event.target;
        event.preventDefault();
        if (request) return;
        if (expiresAt && expiresAt <= Date.now()) {
            expire();
            return;
        }
        const message = event.submitter?.dataset.confirm;
        if (message && !window.confirm(message)) return;
        // A button named "action" can shadow the form's action property.
        load(form.getAttribute("action"), form, event.submitter);
    });

    editors.addEventListener("input", ({ target }) => {
        if (target.type === "color") target.closest(".settings-color-control").style.setProperty("--swatch", target.value);
    });
    editors.addEventListener("click", ({ target }) => {
        const manageStars = target.closest("[data-manage-stars]");
        if (manageStars) {
            openStars(manageStars);
            return;
        }
        const cancel = target.closest("[data-editor-cancel]");
        const details = cancel?.closest("details");
        if (!details) return;
        cancel.form.reset();
        details.open = false;
        details.querySelector("summary").focus();
    });

    starsDialog.querySelector("[data-stars-cancel]").addEventListener("click", () => starsDialog.close());
    starsDialog.addEventListener("cancel", event => { if (request) event.preventDefault(); });
    for (const type of ["resize", "scroll"]) {
        visualViewport?.addEventListener(type, () => { if (starsDialog.open) fitStarsDialog(); });
    }
    reload.addEventListener("click", () => load());
    document.addEventListener("visibilitychange", () => {
        if (!document.hidden && expiresAt && expiresAt <= Date.now()) expire();
    });

    return {
        async open() {
            title.focus();
            await locking;
            if (!screen.hidden) load();
        },
        close() {
            request?.abort();
            request = undefined;
            clearEditors();
            pinForm.hidden = true;
            pinForm.reset();
            status.textContent = "";
            error.hidden = reload.hidden = true;
            locking = fetch("/remote/household/lock", { method: "POST", signal: AbortSignal.timeout?.(5000) }).catch(() => {});
        },
    };
})();
