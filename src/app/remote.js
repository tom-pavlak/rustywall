(() => {
    const buttons = [...document.querySelectorAll("[data-command]")];
    const status = document.querySelector("[data-status]");
    const description = document.querySelector("[data-display-description]");
    const range = document.querySelector("[data-range]");
    const period = document.querySelector("[data-period]");
    const feedback = document.querySelector("[data-feedback]");
    let state;
    let connected = false;
    let pending = false;
    let read;
    let timer;

    function setConnection(online) {
        connected = online;
        const label = online ? "Connected" : "Reconnecting";
        if (status.textContent !== label) status.textContent = label;
        status.dataset.connection = online ? "online" : "offline";
    }

    function updateControls() {
        for (const button of buttons) {
            const action = button.dataset.command;
            button.disabled = !connected || pending ||
                (action === "today" && state?.current) ||
                (action === "previous" && !state?.previous) ||
                (action === "next" && !state?.next);
            if (button.hasAttribute("aria-pressed")) {
                button.setAttribute("aria-pressed", String(action === state?.mode));
            }
        }
    }

    function show(next) {
        state = next;
        setConnection(true);
        const label = state.mode === "agenda" ? "Weekly agenda" : "Four-week calendar";
        const shortDate = new Intl.DateTimeFormat(undefined, {
            month: "short", day: "numeric", timeZone: "UTC",
            ...(state.start.slice(0, 4) !== state.end.slice(0, 4) && { year: "numeric" }),
        });
        const date = value => shortDate.format(new Date(`${value}T12:00:00Z`));
        const dateRange = `${date(state.start)} – ${date(state.end)}`;
        const periodLabel = state.current ? "Current view" : "Browsing weeks";
        if (description.textContent !== label) description.textContent = label;
        if (range.textContent !== dateRange) range.textContent = dateRange;
        if (period.textContent !== periodLabel) period.textContent = periodLabel;
    }

    function schedule() {
        clearTimeout(timer);
        if (!pending && !document.hidden) timer = setTimeout(refresh, connected ? 1000 : 2000);
    }

    async function refresh() {
        if (pending || read || document.hidden) return;
        clearTimeout(timer);
        const request = new AbortController();
        const deadline = setTimeout(() => request.abort(), 5000);
        read = request;
        try {
            const response = await fetch("/remote/state", { signal: request.signal, cache: "no-store" });
            if (!response.ok) throw new Error("Display unavailable");
            const next = await response.json();
            if (read === request) show(next);
        } catch {
            if (read === request) setConnection(false);
        } finally {
            clearTimeout(deadline);
            if (read === request) {
                read = undefined;
                updateControls();
                schedule();
            }
        }
    }

    async function send(action) {
        if (!connected || pending || state?.mode === action) return;
        pending = true;
        read?.abort();
        read = undefined;
        clearTimeout(timer);
        feedback.hidden = true;
        updateControls();
        try {
            const response = await fetch("/remote/state", {
                method: "POST",
                body: new URLSearchParams({ action }),
                signal: AbortSignal.timeout?.(8000),
            });
            if (response.ok) {
                show(await response.json());
            } else {
                feedback.textContent = "The display could not apply that change.";
                feedback.hidden = false;
            }
        } catch {
            setConnection(false);
        } finally {
            pending = false;
            updateControls();
            schedule();
        }
    }

    for (const button of buttons) {
        button.addEventListener("click", () => send(button.dataset.command));
    }

    document.addEventListener("visibilitychange", () => {
        if (document.hidden) clearTimeout(timer);
        else refresh();
    });
    window.addEventListener("online", refresh);
    window.addEventListener("offline", () => {
        read?.abort();
        read = undefined;
        setConnection(false);
        updateControls();
        schedule();
    });
    refresh();
})();
