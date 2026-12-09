(() => {
    const buttons = [...document.querySelectorAll("[data-command]")];
    const status = document.querySelector("[data-status]");
    const description = document.querySelector("[data-display-description]");
    const range = document.querySelector("[data-range]");
    const period = document.querySelector("[data-period]");
    const feedback = document.querySelector("[data-feedback]");
    const rewardFeedback = document.querySelector("[data-rewards-feedback]");
    let state;
    let connected = false;
    let pending = false;
    let read;
    let timer;
    let destination = "display";
    let manageFrom = "chores";
    const navigation = document.querySelector("[data-destinations]");
    const content = document.querySelector(".remote-content");
    const display = document.querySelector("[data-display-controls]");
    const chores = document.querySelector("[data-chores-screen]");
    const rewards = document.querySelector("[data-rewards-screen]");
    const rewardsTab = navigation.querySelector('[data-destination="rewards"]');
    const manageButtons = document.querySelectorAll("[data-manage]");
    const household = document.querySelector("[data-household-screen]");

    function selectDestination(next) {
        const previous = destination;
        destination = next;
        display.hidden = next !== "display";
        chores.hidden = next !== "chores";
        rewards.hidden = next !== "rewards";
        household.hidden = next !== "manage";
        if (next !== previous) content.scrollTop = 0;
        if (previous === "rewards" && next !== "rewards") rewardsScreen.close();
        if (next === "chores") {
            remoteMembers.mount(chores);
            choresScreen.render();
        } else if (next === "rewards") {
            remoteMembers.mount(rewards);
            rewardsScreen.render();
        }
        if (previous === "manage" && next !== "manage") householdScreen.close();
        if (next === "manage") householdScreen.open();
        for (const button of navigation.children) {
            if (button.dataset.destination === (next === "manage" ? manageFrom : next)) button.setAttribute("aria-current", "page");
            else button.removeAttribute("aria-current");
        }
        feedback.hidden = true;
        rewardFeedback.hidden = true;
    }

    function setConnection(online) {
        connected = online;
        const label = online ? "Connected" : "Reconnecting";
        if (status.textContent !== label) status.textContent = label;
        status.dataset.connection = online ? "online" : "offline";
    }

    function updateControls() {
        choresScreen.allowActions(connected && !pending);
        rewardsScreen.allowActions(connected && !pending);
        for (const manage of manageButtons) manage.disabled = !connected || pending || !state?.household;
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
        navigation.hidden = !state.household;
        rewardsTab.hidden = !state.household?.rewards;
        navigation.classList.toggle("remote-destinations-with-rewards", !rewardsTab.hidden);
        if (!state.household) {
            if (destination !== "display") selectDestination("display");
            choresScreen.show(null);
        }
        if (!state.household?.rewards) {
            if (destination === "rewards") selectDestination(state.household ? "chores" : "display");
            rewardsScreen.show(null);
        }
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
            if (read !== request) return;
            show(next);
            const screen = destination === "chores" ? choresScreen : destination === "rewards" ? rewardsScreen : undefined;
            if (screen && next.household?.version !== screen.version) {
                const reading = destination;
                const view = await fetch(`/remote/${reading}`, { signal: request.signal, cache: "no-store" });
                if (!view.ok) throw new Error("Household unavailable");
                const household = await view.json();
                if (read === request && destination === reading) screen.show(household);
            }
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

    async function send(fields, kind = "state") {
        if (!connected || pending || (kind === "state" && state?.mode === fields.action)) return "uncertain";
        pending = true;
        read?.abort();
        read = undefined;
        clearTimeout(timer);
        const notice = kind === "rewards" ? rewardFeedback : feedback;
        notice.hidden = true;
        updateControls();
        try {
            const response = await fetch(`/remote/${kind}`, {
                method: "POST",
                body: new URLSearchParams(fields),
                signal: AbortSignal.timeout?.(8000),
            });
            if (kind !== "state" && (response.ok || response.status === 409)) {
                const result = await response.json();
                if (kind === "rewards") rewardsScreen.show(result.view);
                else choresScreen.show(result.household);
                if (result.message) {
                    notice.textContent = result.message;
                    notice.hidden = false;
                } else if (kind === "rewards") {
                    const label = { redeem: "Reward redeemed.", clear_goal: "Personal goal cleared.", select_goal: "Personal goal saved." }[fields.action];
                    notice.textContent = label;
                    notice.hidden = !label;
                }
                return response.ok ? "accepted" : "rejected";
            } else if (response.ok) {
                show(await response.json());
            } else {
                notice.textContent = kind === "state" ? "The display could not apply that change." : "The change could not be confirmed.";
                notice.hidden = false;
                return "uncertain";
            }
        } catch {
            setConnection(false);
            return "uncertain";
        } finally {
            pending = false;
            updateControls();
            schedule();
        }
    }

    for (const button of buttons) {
        button.addEventListener("click", () => send({ action: button.dataset.command }));
    }

    navigation.addEventListener("click", event => {
        const target = event.target.closest("[data-destination]");
        if (!target) return;
        selectDestination(target.dataset.destination);
        refresh();
    });
    chores.addEventListener("click", event => {
        const target = event.target.closest("[data-chore-action]");
        if (!target || target.disabled) return;
        send({
            action: target.dataset.choreAction,
            member: choresScreen.member,
            occurrence: target.dataset.occurrence,
            version: target.dataset.version,
        }, "chores");
    });
    for (const manage of manageButtons) {
        manage.addEventListener("click", () => {
            manageFrom = destination;
            selectDestination("manage");
        });
    }
    household.querySelector("[data-manage-done]").addEventListener("click", () => {
        const next = manageFrom === "rewards" && state?.household?.rewards ? "rewards" : "chores";
        selectDestination(next);
        (next === "rewards" ? rewards : chores).querySelector("[data-manage]").focus();
        refresh();
    });

    rewardsScreen.bind(fields => send(fields, "rewards"));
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
    if (location.hash === "#chores") selectDestination("chores");
    else if (location.hash === "#rewards") selectDestination("rewards");
    refresh();
})();
