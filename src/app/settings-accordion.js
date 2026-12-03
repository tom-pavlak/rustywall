(() => {
    const panels = [...document.querySelectorAll("details.settings-section")];
    const key = "rustywall-open-settings";
    let restored = [];
    try {
        const value = JSON.parse(sessionStorage.getItem(key));
        if (Array.isArray(value)) restored = value;
    } catch {
        // Expansion still works when session storage is unavailable.
    }

    function remember() {
        try {
            sessionStorage.setItem(key, JSON.stringify(panels.filter(panel => panel.open).map(panel => panel.id)));
        } catch {
            // Expansion still works when session storage is unavailable.
        }
    }

    for (const panel of panels) {
        if (restored.includes(panel.id)) panel.open = true;
        panel.addEventListener("toggle", remember);
    }
    window.addEventListener("pagehide", remember);

    function revealAnchor() {
        const target = document.getElementById(location.hash.slice(1));
        const panel = target?.closest("details.settings-section");
        if (!panel) return;
        for (let detail = target.closest("details"); detail; detail = detail.parentElement.closest("details")) {
            detail.open = true;
        }
        requestAnimationFrame(() => target.scrollIntoView({ block: "start" }));
    }

    window.addEventListener("hashchange", revealAnchor);
    document.addEventListener("invalid", ({ target }) => {
        for (let detail = target.closest("details"); detail; detail = detail.parentElement.closest("details")) {
            detail.open = true;
        }
    }, true);
    const error = document.querySelector(".settings-section[open] [role=alert]");
    if (error) {
        requestAnimationFrame(() => error.scrollIntoView({ block: "nearest" }));
    } else {
        revealAnchor();
    }
    remember();
})();
