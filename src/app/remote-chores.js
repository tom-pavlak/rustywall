function remoteElement(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
}

function remoteStars(amount, reward = false, target) {
    const label = remoteElement("span", "chore-stars");
    label.setAttribute("role", "img");
    const spoken = target === undefined
        ? `${reward ? "Earn " : ""}${amount} ${amount === 1 ? "star" : "stars"}`
        : `${amount} of ${target} stars`;
    label.setAttribute("aria-label", spoken);
    const value = target === undefined ? (reward ? `+${amount}` : String(amount)) : `${amount} / ${target}`;
    label.append(value, document.querySelector("[data-star-icon]").content.cloneNode(true));
    if (!reward) label.style.setProperty("--balance-width", 1.4 + value.length * 0.65);
    return label;
}

function memberPicker(people, select) {
    people.addEventListener("click", event => {
        const target = event.target.closest("[data-member]");
        if (!target) return;
        const id = target.dataset.member;
        select(id);
        for (const button of people.children) {
            const selected = button.dataset.member === id;
            button.setAttribute("aria-pressed", String(selected));
            if (selected) button.focus({ preventScroll: true });
        }
    });

    return (members, selected) => {
        const member = members?.find(person => person.id === selected) ?? members?.[0];
        people.replaceChildren(...(members ?? []).map(person => {
            const button = remoteElement("button", "remote-person");
            button.type = "button";
            button.dataset.member = person.id;
            button.setAttribute("aria-pressed", String(person.id === member.id));
            button.style.setProperty("--member-color", person.color);
            const identity = remoteElement("span", "remote-person-identity");
            const dot = remoteElement("span", "remote-member-dot");
            identity.append(dot, remoteElement("span", "remote-person-name", person.name));
            button.append(identity);
            if (person.balance !== undefined) button.append(remoteStars(person.balance));
            return button;
        }));
        return member;
    };
}

const remoteMembers = (() => {
    const people = document.querySelector("[data-members]");
    if (!people) return;
    let selected;
    let onSelect;
    try { selected = localStorage.getItem("rustywall-member"); } catch { /* Private mode. */ }

    const show = memberPicker(people, id => {
        selected = id;
        try { localStorage.setItem("rustywall-member", selected); } catch { /* Still usable. */ }
        onSelect();
    });

    return {
        get selected() { return selected; },
        member(members) {
            return members?.find(person => person.id === selected);
        },
        mount(screen) {
            screen.querySelector("[data-members-after]").after(people);
        },
        show(members, rerender) {
            onSelect = rerender;
            const member = show(members, selected);
            if (member) selected = member.id;
            return member;
        },
    };
})();

function choreAction(entry, kind, label, className, actionable) {
    const button = remoteElement("button", className, label);
    button.type = "button";
    if (label) button.setAttribute("aria-label", `${label} ${entry.title}`);
    button.dataset.choreAction = kind;
    button.dataset.occurrence = entry.id;
    button.dataset.version = entry.version;
    button.disabled = !actionable;
    return button;
}

function choreRow(entry, extra, actionable) {
    const row = remoteElement("li", "remote-chore-row");
    const title = remoteElement("span", "remote-chore-title", entry.title);
    if (extra) {
        const text = remoteElement("div", "remote-chore-text");
        text.append(title);
        if (entry.stars) text.append(remoteStars(entry.stars, true));
        const repeat = { daily: "Daily", weekly: "Weekly", selected: "Selected days" }[entry.repeat];
        if (repeat) text.append(remoteElement("small", "remote-chore-repeat", repeat));
        row.append(text, choreAction(entry, "claim", "Claim", "remote-chore-action", actionable));
        return row;
    }

    const toggle = choreAction(entry, entry.done ? "undo" : "complete", undefined, "remote-chore-toggle", actionable);
    toggle.setAttribute("aria-pressed", String(entry.done));
    const mark = remoteElement("span", "chore-check");
    mark.setAttribute("aria-hidden", "true");
    mark.toggleAttribute("data-done", entry.done);
    title.classList.toggle("chore-title-done", entry.done);
    const text = remoteElement("span", "remote-chore-text");
    text.append(title);
    if (!entry.done && entry.stars) text.append(remoteStars(entry.stars, true));
    toggle.append(mark, text);
    row.append(toggle);
    if (!entry.done && entry.claimed) row.append(choreAction(entry, "release", "Release", "remote-chore-release", actionable));
    return row;
}

function choreList(entries, extra, actionable) {
    const rows = remoteElement("ul", "remote-chore-list");
    for (const entry of entries) rows.append(choreRow(entry, extra, actionable));
    return rows;
}

function choreFields(button, member) {
    return {
        action: button.dataset.choreAction,
        member,
        occurrence: button.dataset.occurrence,
        version: button.dataset.version,
    };
}

function householdMemberPrompt(screen) {
    return screen.querySelector("[data-manage]")
        ? "Add a household member in Manage to get started."
        : "Add a household member from the phone remote to get started.";
}

const choresScreen = (() => {
    const screen = document.querySelector("[data-chores-screen]");
    if (!screen) return;
    const viewport = screen.closest(".remote-content");
    const sharedMembers = Boolean(screen.closest("[data-shared-members]"));
    const mineCard = screen.querySelector("[data-mine-card]");
    const availableCard = screen.querySelector("[data-available-card]");
    const progressLabel = screen.querySelector("[data-progress-label]");
    const mine = screen.querySelector("[data-my-chores]");
    const available = screen.querySelector("[data-available-chores]");
    const loading = screen.querySelector("[data-chore-loading]");
    let household;
    let actionable = false;

    function render() {
        const member = sharedMembers ? remoteMembers.member(household?.members)
            : remoteMembers.show(household?.members, render);
        loading.hidden = Boolean(member);
        mineCard.hidden = availableCard.hidden = !member;
        if (!member) {
            loading.textContent = household ? householdMemberPrompt(screen) : "Loading chores…";
            mine.replaceChildren();
            available.replaceChildren();
            return;
        }
        const items = household.entries.filter(entry => entry.owner === member.id);
        const complete = items.filter(entry => entry.done).length;
        progressLabel.textContent = `${complete} of ${items.length} complete`;
        mine.replaceChildren();
        for (const [label, matches] of [
            ["Today", entry => entry.repeat === "daily" || entry.repeat === "selected"],
            ["This week", entry => entry.repeat === "weekly"],
            ["Other chores", entry => entry.repeat === "once"],
        ]) {
            const group = items.filter(matches);
            if (group.length) {
                const section = remoteElement("section", "remote-chore-group");
                section.append(remoteElement(sharedMembers ? "h4" : "h3", "", label), choreList(group, false, actionable));
                mine.append(section);
            }
        }
        if (!items.length) mine.append(remoteElement("p", "remote-chore-empty", "No chores assigned."));
        const extras = household.entries.filter(entry => entry.owner === null);
        available.replaceChildren(extras.length ? choreList(extras, true, actionable)
            : remoteElement("p", "remote-chore-empty", "No chores available to claim."));
    }

    return {
        get version() { return household?.version; },
        get member() { return remoteMembers.selected; },
        render,
        show(view) {
            if (household?.version === view?.version) return;
            const scroll = viewport.scrollTop;
            household = view;
            if (sharedMembers || screen.querySelector("[data-members]")) render();
            viewport.scrollTop = scroll;
        },
        allowActions(allowed) {
            actionable = allowed;
            for (const button of screen.querySelectorAll("[data-chore-action]")) button.disabled = !allowed;
        },
    };
})();
