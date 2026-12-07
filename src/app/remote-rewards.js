const rewardsScreen = (() => {
    const screen = document.querySelector("[data-rewards-screen]");
    if (!screen) return;
    const sharedMembers = Boolean(screen.closest("[data-shared-members]"));
    const subheading = sharedMembers ? "h3" : "h2";
    const content = screen.querySelector("[data-rewards-content]");
    const dialog = screen.querySelector("[data-redeem-dialog]");
    const dialogError = dialog.querySelector("[data-redeem-error]");
    const confirm = dialog.querySelector("[data-redeem-confirm]");
    const cancel = dialog.querySelector("[data-redeem-cancel]");
    const date = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", timeZone: "UTC" });
    let view;
    let send;
    let command;
    let allowed = false;
    let redeeming = false;

    const name = reward => reward.emoji ? `${reward.emoji} ${reward.title}` : reward.title;
    const starCount = amount => `${amount} ${amount === 1 ? "star" : "stars"}`;

    function section(title) {
        const node = remoteElement("section", "remote-chore-card");
        node.append(remoteElement(subheading, "", title));
        return node;
    }

    function action(label, listener, className = "remote-chore-action") {
        const button = remoteElement("button", className, label);
        button.type = "button";
        button.dataset.rewardAction = "";
        button.disabled = !allowed;
        button.addEventListener("click", listener);
        return button;
    }

    function goalPanel(heading, reward, balance, target, reached, note, color) {
        const group = section(heading);
        const panel = remoteElement("div", "remote-goal-panel");
        const headline = remoteElement("div", "remote-reward-line");
        headline.append(remoteElement("p", "", name(reward)), remoteStars(balance, false, target));
        const progress = remoteElement("progress", "reward-progress");
        progress.setAttribute("aria-label", `${heading} progress`);
        progress.max = target;
        progress.value = reached ? target : Math.max(0, Math.min(balance, target));
        if (color) panel.style.setProperty("--goal-color", color);
        panel.append(headline, progress, remoteElement("p", "remote-reward-note", note));
        group.append(panel);
        return { group, panel };
    }

    function ask(reward, member) {
        const bytes = crypto.getRandomValues(new Uint8Array(16));
        command = {
            action: "redeem", member: member.id, reward: reward.id, cost: reward.cost,
            version: view.versions[member.id] ?? 0,
            request: Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join(""),
        };
        dialog.querySelector("h2").textContent = `Redeem ${name(reward)}?`;
        dialog.querySelector("#redeem-details").textContent =
            `Spend ${starCount(reward.cost)}. You'll have ${starCount(member.balance - reward.cost)} left.`;
        dialogError.hidden = true;
        confirm.textContent = "Redeem";
        dialog.showModal();
        cancel.focus();
    }

    function personal(member, goal) {
        const reward = goal.reward;
        const ready = member.balance >= reward.cost;
        const { group, panel } = goalPanel("My goal", reward, member.balance, reward.cost, ready,
            ready ? "Ready to redeem" : `${starCount(reward.cost - member.balance)} to go`, member.color);
        const actions = remoteElement("div", "remote-reward-actions");
        if (ready) actions.append(action("Redeem", () => ask(reward, member)));
        actions.append(action("Change goal", () => {
            const catalog = content.querySelector("[data-reward-catalog]");
            catalog?.querySelector(subheading).focus();
            catalog?.scrollIntoView({ block: "start" });
        }, "remote-chore-release"));
        actions.append(action("Clear goal", () => send({ action: "clear_goal", member: member.id }), "remote-chore-release"));
        panel.append(actions);
        return group;
    }

    function catalog(member, goal) {
        const group = section(sharedMembers ? "Available rewards" : "Reward catalog");
        group.dataset.rewardCatalog = "";
        group.querySelector(subheading).tabIndex = -1;
        const rows = remoteElement("ul", "remote-chore-list remote-chore-list-card");
        for (const reward of view.catalog) {
            if (reward.eligible && !reward.eligible.includes(member.id)) continue;
            const row = remoteElement("li", "remote-chore-row remote-reward-row");
            const details = remoteElement("div", "remote-chore-text");
            details.append(remoteElement("span", "remote-chore-title", name(reward)), remoteStars(reward.cost));
            const actions = remoteElement("div", "remote-reward-actions");
            if (member.balance >= reward.cost) {
                const redeem = action("Redeem", () => ask(reward, member));
                redeem.setAttribute("aria-label", `Redeem ${reward.title}`);
                actions.append(redeem);
            } else {
                details.append(remoteElement("small", "remote-chore-repeat", `${starCount(reward.cost - member.balance)} to go`));
            }
            if (goal?.reward.id === reward.id) {
                details.append(remoteElement("small", "remote-chore-repeat", "Current goal"));
            } else {
                const goalButton = action("Set goal", () => send({ action: "select_goal", member: member.id, reward: reward.id }), "remote-chore-release");
                goalButton.setAttribute("aria-label", `Set ${reward.title} as your goal`);
                actions.append(goalButton);
            }
            row.append(details, actions);
            rows.append(row);
        }
        group.append(rows.children.length ? rows : remoteElement("p", "remote-reward-note", "No rewards available yet."));
        return group;
    }

    function recent(redemptions) {
        const group = section("Recently redeemed");
        const rows = remoteElement("ul", "remote-chore-list remote-chore-list-card");
        for (const reward of redemptions) {
            const row = remoteElement("li", "remote-chore-row remote-reward-row");
            const details = remoteElement("div", "remote-chore-text");
            const day = date.format(new Date(`${reward.day}T12:00:00Z`));
            details.append(remoteElement("span", "remote-chore-title", name(reward)), remoteStars(reward.cost),
                remoteElement("small", "remote-chore-repeat", reward.reversed ? `${day} · Reversed` : day));
            row.append(details);
            rows.append(row);
        }
        group.append(rows);
        return group;
    }

    function render() {
        const member = sharedMembers ? remoteMembers.member(view?.members)
            : remoteMembers.show(view?.members, render);
        content.replaceChildren();
        if (!view) {
            content.append(remoteElement("p", "remote-reward-note", "Loading rewards…"));
            return;
        }
        const family = view.goals.family;
        if (family) {
            const { group } = goalPanel("Family goal", family, family.earned, family.target, family.achieved,
                family.achieved ? "Achieved together!" : `${family.target - family.earned} more stars together!`);
            content.append(group);
        }
        if (!member) {
            if (!sharedMembers) content.append(remoteElement("p", "remote-reward-note", householdMemberPrompt(screen)));
            return;
        }
        const goal = view.goals.personal.find(goal => goal.member === member.id);
        if (goal) content.append(personal(member, goal));
        content.append(catalog(member, goal));
        const history = view.recent[member.id];
        if (history?.length) content.append(recent(history));
    }

    cancel.addEventListener("click", () => dialog.close());
    dialog.addEventListener("cancel", event => { if (redeeming) event.preventDefault(); });
    confirm.addEventListener("click", async () => {
        if (!command || redeeming || !allowed) return;
        redeeming = true;
        cancel.disabled = confirm.disabled = true;
        const outcome = await send(command);
        redeeming = false;
        cancel.disabled = false;
        confirm.disabled = !allowed;
        if (outcome === "uncertain" && dialog.open) {
            dialogError.textContent = "Could not confirm the redemption. Try again to check it safely.";
            dialogError.hidden = false;
            confirm.textContent = "Try again";
        } else if (dialog.open) {
            dialog.close();
            content.querySelector(subheading)?.scrollIntoView({ block: "nearest" });
        }
    });
    dialog.addEventListener("close", () => { command = undefined; });

    return {
        bind(callback) { send = callback; },
        get version() { return view?.version; },
        render,
        close() { if (dialog.open) dialog.close(); },
        show(next) {
            if (view?.version === next?.version) return;
            const viewport = screen.closest(".remote-content");
            const scroll = viewport.scrollTop;
            view = next;
            if (!screen.hidden) render();
            viewport.scrollTop = scroll;
        },
        allowActions(next) {
            allowed = next;
            confirm.disabled = !allowed || redeeming;
            for (const button of content.querySelectorAll("[data-reward-action]")) button.disabled = !allowed;
        },
    };
})();
