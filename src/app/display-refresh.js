function observeDisplayLayout(layout, elements, signal) {
    let frame;
    function schedule() {
        if (signal.aborted || frame !== undefined) return;
        frame = requestAnimationFrame(() => {
            frame = undefined;
            layout();
        });
    }

    layout();
    document.fonts?.ready.then(schedule);
    if (typeof ResizeObserver === "function") {
        const observer = new ResizeObserver(schedule);
        for (const element of elements) observer.observe(element);
        signal.addEventListener("abort", () => observer.disconnect(), { once: true });
    } else {
        window.addEventListener("resize", schedule, { signal });
    }
    signal.addEventListener("abort", () => {
        if (frame !== undefined) cancelAnimationFrame(frame);
    }, { once: true });
}

const regionSelectors = [".board-header", ".calendar-layout, .weekly-agenda", ".agenda", ".wall-version"];

function scrollTarget(region) {
    return region.querySelector(".calendar-viewport") ?? region;
}

function readDisplay(page) {
    const board = page.querySelector(".board");
    const fit = page.getElementById("calendar-week-fit");
    if (!board || !fit) return null;

    // Compare the server markup before fitting adds styles and overflow notices.
    const regions = regionSelectors.map(selector => {
        const node = board.querySelector(selector);
        return { node, markup: node?.outerHTML };
    });
    if (!regions[0].node || !regions[1].node) return null;
    return { board, fit, regions };
}

document.addEventListener("keydown", event => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (event.key === "F2") {
        event.preventDefault();
        window.location.assign("/settings");
    }
});

document.addEventListener("DOMContentLoaded", async () => {
    const display = readDisplay(document);
    if (!display) return;
    const { board, fit, regions } = display;
    let layout;
    let keyboardChange = false;
    let generation = 0;
    function fitDisplay() {
        layout?.abort();
        layout = new AbortController();
        const [, display, sidebar] = regions.map(region => region.node);
        if (display.matches(".weekly-agenda")) fitWeeklyAgenda(display, layout.signal);
        else {
            const calendar = scrollTarget(display);
            fitSchoolMenus(display, calendar, layout.signal);
            fitEventTitles(calendar, layout.signal);
        }
        fitSidebar(sidebar, layout.signal);
    }

    try {
        // Fit the initial rows after the display fonts load.
        const classes = document.documentElement.classList;
        if (classes.contains("event-wrap-pending") || classes.contains("weekly-agenda-pending")) {
            board.getBoundingClientRect();
            await document.fonts?.ready;
        }
        fitDisplay();
    } finally {
        document.documentElement.classList.remove("event-wrap-pending", "weekly-agenda-pending");
    }

    function applyDisplay(next) {
        let needsLayout = false;
        for (const name of board.getAttributeNames()) {
            if (next.board.hasAttribute(name)) continue;
            board.removeAttribute(name);
            needsLayout = true;
        }
        for (const { name, value } of next.board.attributes) {
            if (board.getAttribute(name) === value) continue;
            board.setAttribute(name, value);
            needsLayout = true;
        }
        if (fit.textContent !== next.fit.textContent) {
            fit.textContent = next.fit.textContent;
            needsLayout = true;
        }

        const restoreScroll = [];
        next.regions.forEach(({ node, markup }, index) => {
            const current = regions[index];
            if (current.markup === markup) return;
            if (index === 0) {
                current.node.replaceChildren(...node.childNodes);
                current.markup = markup;
                return;
            }
            if (node && current.node) {
                const previous = scrollTarget(current.node);
                const upcoming = scrollTarget(node);
                const { scrollLeft, scrollTop } = previous;
                const focused = document.activeElement === previous;
                current.node.replaceWith(node);
                restoreScroll.push(() => {
                    upcoming.scrollLeft = scrollLeft;
                    upcoming.scrollTop = scrollTop;
                    if (focused) upcoming.focus({ preventScroll: true });
                });
            } else if (node) {
                const following = regions.slice(index + 1).find(region => region.node);
                board.insertBefore(node, following?.node ?? null);
            } else {
                current.node.remove();
            }
            regions[index] = { node, markup };
            needsLayout = true;
        });
        // Fit the new rows in this task, before the browser can paint them.
        if (needsLayout) fitDisplay();
        for (const restore of restoreScroll) restore();
    }

    function refreshDelay(page) {
        return Number(page.querySelector('meta[name="rustywall-refresh"]')?.content) * 1000;
    }

    async function fetchDisplay() {
        try {
            const response = await fetch(window.location.pathname + window.location.search, { signal: AbortSignal.timeout?.(10000) });
            if (response.ok) {
                return new DOMParser().parseFromString(await response.text(), "text/html");
            }
        } catch {
            // A failed request leaves the last display in place.
        }
    }

    const delay = refreshDelay(document);
    if (!(delay > 0)) return;

    let nextRefresh = Date.now() + delay;
    let timer;
    let checking = false;

    async function check() {
        if (checking || keyboardChange) return;
        clearTimeout(timer);
        checking = true;
        const reading = generation;
        try {
            let changed = false;
            try {
                const response = await fetch("/remote/state", { signal: AbortSignal.timeout?.(2000) });
                if (response.ok) {
                    const state = await response.json();
                    const household = state.household?.sidebar ? state.household.version : undefined;
                    changed = state.mode !== board.dataset.displayMode || state.start !== board.dataset.displayStart ||
                        household !== board.dataset.householdVersion;
                }
            } catch {
                // The regular display refresh still runs if the remote is unavailable.
            }
            if (reading !== generation || (!changed && Date.now() < nextRefresh)) return;
            const page = await fetchDisplay();
            if (reading !== generation) return;
            const next = page && readDisplay(page);
            const nextDelay = page && refreshDelay(page);
            if (next && nextDelay > 0) {
                applyDisplay(next);
                nextRefresh = Date.now() + nextDelay;
            } else {
                nextRefresh = Date.now() + 5000;
            }
        } finally {
            checking = false;
            timer = setTimeout(check, reading === generation ? 1000 : 0);
        }
    }

    document.addEventListener("keydown", async event => {
        if (event.key.toLowerCase() !== "a" || event.repeat || keyboardChange ||
            event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
        event.preventDefault();
        keyboardChange = true;
        generation++;
        try {
            await fetch("/remote/state", {
                method: "POST",
                body: new URLSearchParams({ action: "toggle" }),
                signal: AbortSignal.timeout?.(5000),
            });
        } catch {
            // Keep the current display if the command could not reach the server.
        } finally {
            keyboardChange = false;
            check();
        }
    });

    timer = setTimeout(check, 1000);
}, { once: true });
