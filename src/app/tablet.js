(() => {
    const board = document.querySelector(".tablet");
    const homeChores = board.querySelector("[data-tablet-home-chores]");
    const householdUrl = choresScreen ? "/tablet/household" : homeChores ? "/remote/chores" : null;
    const feedback = board.querySelector("[data-tablet-feedback]");
    const rewardFeedback = board.querySelector("[data-rewards-feedback]");
    const content = board.querySelector(".tablet-content");
    const eventDialog = board.querySelector("[data-tablet-event-dialog]");
    const parts = new Map([...board.querySelectorAll("[data-tablet-part]")].map(node =>
        [node.dataset.tabletPart, { node, markup: node.outerHTML }]));
    let refreshAfterDialog = false;
    let displayTimer;
    let householdTimer;
    let displayRead;
    let householdRead;
    let pending = false;
    let available = false;
    let homeHousehold;

    function scheduleDisplay(delay = 5000) {
        clearTimeout(displayTimer);
        if (!pending && !document.hidden) displayTimer = setTimeout(refreshDisplay, delay);
    }

    function refreshDelay(page) {
        return 1000 * Number(page.querySelector('meta[name="rustywall-refresh"]').content);
    }

    function updateDisplay(page) {
        const next = page.querySelector(".tablet");
        if (!next) return;
        for (const name of ["data-tablet-view", "data-chores-enabled", "data-rewards-enabled"]) {
            if (board.getAttribute(name) !== next.getAttribute(name)) {
                location.reload();
                return;
            }
        }
        for (const name of ["style", "data-background", "data-season", "data-light", "data-custom-accent", "data-calendar-enlarged"]) {
            const value = next.getAttribute(name);
            if (value === null) board.removeAttribute(name);
            else if (board.getAttribute(name) !== value) board.setAttribute(name, value);
        }

        for (const node of next.querySelectorAll("[data-tablet-part]")) {
            const part = parts.get(node.dataset.tabletPart);
            const markup = node.outerHTML;
            if (!part || part.markup === markup) continue;
            if (node.dataset.tabletPart === "calendar" && eventDialog?.open) {
                refreshAfterDialog = true;
                continue;
            }

            const scrollTop = content.scrollTop;
            const scrollSelector = ".calendar-viewport, .weekly-agenda-card, .agenda-module";
            const scroll = [...part.node.querySelectorAll(scrollSelector)]
                .map(region => [region.scrollLeft, region.scrollTop]);
            const focused = part.node.contains(document.activeElement) ? document.activeElement : null;
            part.node.replaceWith(node);
            Object.assign(part, { node, markup });
            content.scrollTop = scrollTop;
            node.querySelectorAll(scrollSelector).forEach((region, index) => {
                if (scroll[index]) region.scrollTo(...scroll[index]);
            });
            if (focused) {
                let control;
                if (focused.matches(".calendar-viewport")) {
                    control = node.querySelector(".calendar-viewport");
                } else if (focused.hasAttribute("data-tablet-event")) {
                    control = [...node.querySelectorAll("[data-tablet-event]")].find(button =>
                        button.dataset.eventTitle === focused.dataset.eventTitle &&
                        button.dataset.eventWhen === focused.dataset.eventWhen);
                    control ??= node.querySelector(".calendar-viewport");
                } else {
                    control = [...node.querySelectorAll("a[href]")].find(link =>
                        link.getAttribute("href") === focused.getAttribute("href"));
                }
                control?.focus({ preventScroll: true });
            }
        }
    }

    async function read(url, controller, json = false) {
        const deadline = setTimeout(() => controller.abort(), 5000);
        try {
            const response = await fetch(url, { signal: controller.signal, cache: "no-store" });
            if (!response.ok) throw new Error("Unavailable");
            return json ? await response.json() : await response.text();
        } finally {
            clearTimeout(deadline);
        }
    }

    async function refreshDisplay() {
        if (pending || displayRead || document.hidden) return;
        clearTimeout(displayTimer);
        const request = new AbortController();
        displayRead = request;
        let delay = 5000;
        try {
            const html = await read(location.pathname + location.search, request);
            if (displayRead !== request) return;
            const page = new DOMParser().parseFromString(html, "text/html");
            updateDisplay(page);
            delay = refreshDelay(page);
        } catch {
            // Keep the last rendered schedule during a connection interruption.
        } finally {
            if (displayRead === request) {
                displayRead = undefined;
                scheduleDisplay(delay);
            }
        }
    }

    function showWorkspace({ chores, rewards }) {
        if (choresScreen.version === chores.version) return;
        remoteMembers.show(chores.members, () => {
            choresScreen.render();
            rewardsScreen?.render();
            showFeedback(feedback);
            showFeedback(rewardFeedback);
        });
        choresScreen.show(chores);
        rewardsScreen?.show(rewards);
    }

    function showHomeChores(view) {
        if (!view || homeHousehold?.version === view.version) return;
        const focus = homeChores.contains(document.activeElement) ? document.activeElement : null;
        const scroll = homeChores.scrollTop;
        homeHousehold = view;
        const groups = [];
        for (const member of view.members) {
            const group = remoteElement("section", "tablet-member-chores");
            group.dataset.owner = member.id;
            group.style.setProperty("--member-color", member.color);
            const heading = remoteElement("h3", "tablet-member-heading");
            const name = remoteElement("span", "remote-person-identity");
            name.append(remoteElement("span", "remote-member-dot"), remoteElement("span", "remote-person-name", member.name));
            heading.append(name);
            if (member.balance !== undefined) heading.append(remoteStars(member.balance));
            group.append(heading);
            const entries = view.entries.filter(entry => entry.owner === member.id);
            if (entries.length) group.append(choreList(entries, false, available && !pending));
            groups.push(group);
        }
        if (!view.entries.some(entry => entry.owner !== null)) groups.push(
            remoteElement("p", "remote-chore-empty", view.members.length
                ? "No chores assigned."
                : householdMemberPrompt(homeChores)),
        );
        homeChores.replaceChildren(...groups);
        homeChores.scrollTop = scroll;
        if (focus?.dataset.occurrence) {
            [...homeChores.querySelectorAll("[data-occurrence]")].find(button =>
                button.dataset.occurrence === focus.dataset.occurrence &&
                (button.dataset.choreAction === focus.dataset.choreAction ||
                    button.matches(".remote-chore-toggle") && focus.matches(".remote-chore-toggle")))?.focus({ preventScroll: true });
        }
    }

    function updateActions() {
        const allowed = available && !pending;
        choresScreen?.allowActions(allowed);
        rewardsScreen?.allowActions(allowed);
        for (const button of homeChores?.querySelectorAll("[data-chore-action]") ?? []) button.disabled = !allowed;
    }

    function showFeedback(notice, message) {
        if (!notice) return;
        if (message) notice.textContent = message;
        notice.hidden = !message;
    }

    function scheduleHousehold() {
        clearTimeout(householdTimer);
        if (householdUrl && !pending && !document.hidden) householdTimer = setTimeout(refreshHousehold, 5000);
    }

    async function refreshHousehold() {
        if (!householdUrl || pending || householdRead || document.hidden) return;
        clearTimeout(householdTimer);
        const request = new AbortController();
        householdRead = request;
        try {
            const view = await read(householdUrl, request, true);
            if (householdRead !== request) return;
            if (!available && feedback?.textContent === "Reconnecting to the household…") showFeedback(feedback);
            available = true;
            if (choresScreen) {
                if (Boolean(view.rewards) !== Boolean(rewardsScreen)) {
                    available = false;
                    refreshDisplay();
                    return;
                }
                showWorkspace(view);
            } else {
                const goalMayHaveChanged = homeHousehold && homeHousehold.version !== view.version;
                showHomeChores(view);
                if (goalMayHaveChanged) refreshDisplay();
            }
        } catch {
            if (householdRead !== request) return;
            available = false;
            showFeedback(feedback, "Reconnecting to the household…");
            refreshDisplay();
        } finally {
            if (householdRead === request) {
                householdRead = undefined;
                updateActions();
                scheduleHousehold();
            }
        }
    }

    async function send(fields, kind) {
        if (!available || pending) return "uncertain";
        pending = true;
        householdRead?.abort();
        householdRead = undefined;
        displayRead?.abort();
        displayRead = undefined;
        clearTimeout(householdTimer);
        clearTimeout(displayTimer);
        const notice = kind === "rewards" ? rewardFeedback : feedback;
        showFeedback(notice);
        updateActions();
        try {
            const response = await fetch(`/remote/${kind}`, {
                method: "POST",
                body: new URLSearchParams(fields),
                signal: AbortSignal.timeout?.(8000),
            });
            if (!response.ok && response.status !== 409) throw new Error("Unconfirmed change");
            const result = await response.json();
            if (homeChores) showHomeChores(result.household);
            const success = { redeem: "Reward redeemed.", clear_goal: "Personal goal cleared.", select_goal: "Personal goal saved." };
            showFeedback(notice, result.message ?? success[fields.action]);
            return response.ok ? "accepted" : "rejected";
        } catch {
            showFeedback(notice, "The change could not be confirmed.");
            return "uncertain";
        } finally {
            pending = false;
            if (choresScreen) {
                available = false;
                updateActions();
                refreshHousehold();
                scheduleDisplay(refreshDelay(document));
            } else {
                updateActions();
                scheduleHousehold();
                refreshDisplay();
            }
        }
    }

    eventDialog?.addEventListener("close", () => {
        if (!refreshAfterDialog) return;
        refreshAfterDialog = false;
        refreshDisplay();
    });
    board.addEventListener("click", event => {
        const eventButton = event.target.closest("[data-tablet-event]");
        if (eventButton && eventDialog && !eventDialog.open) {
            eventDialog.querySelector("#tablet-event-title").textContent = eventButton.dataset.eventTitle;
            eventDialog.querySelector("#tablet-event-when").textContent = eventButton.dataset.eventWhen;
            eventDialog.showModal();
            return;
        }
        const button = event.target.closest("[data-chore-action]");
        if (!button || button.disabled) return;
        const member = button.closest("[data-owner]")?.dataset.owner ?? choresScreen?.member;
        if (member) send(choreFields(button, member), "chores");
    });
    rewardsScreen?.bind(fields => send(fields, "rewards"));
    document.addEventListener("visibilitychange", () => {
        if (document.hidden) {
            clearTimeout(displayTimer);
            clearTimeout(householdTimer);
        } else {
            refreshDisplay();
            refreshHousehold();
        }
    });
    window.addEventListener("online", () => {
        refreshDisplay();
        refreshHousehold();
    });
    scheduleDisplay(refreshDelay(document));
    refreshHousehold();
})();
