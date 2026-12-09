function fitWeeklyAgenda(agenda, signal) {
    const menus = Array.from(agenda.querySelectorAll(".weekly-agenda-meals"));
    const cards = Array.from(agenda.querySelectorAll(".weekly-agenda-events"), list => {
        const dates = Array.from(list.querySelectorAll("[data-agenda-date]"));
        const groups = dates.length ? dates : [list];
        return {
            list,
            body: list.parentElement,
            more: list.nextElementSibling,
            dates,
            groups: groups.map(group => ({
                group,
                rows: Array.from(group.querySelectorAll(".weekly-agenda-event, [data-agenda-row]")),
            })),
        };
    });

    function visibleRows({ list, body, more, groups }) {
        const bounds = body.getBoundingClientRect();
        if (list.getBoundingClientRect().bottom <= bounds.bottom) {
            return new Set(groups.flatMap(({ rows }) => rows));
        }

        const capacity = more.getBoundingClientRect().top - bounds.top;
        const groupGap = parseFloat(getComputedStyle(list).rowGap);
        let remaining = capacity;
        const shown = new Set();
        for (const { group, rows } of groups) {
            const heading = rows[0].getBoundingClientRect().top - group.getBoundingClientRect().top;
            const rowGap = parseFloat(getComputedStyle(rows[0].parentElement).rowGap);
            let spacing = heading + (shown.size ? groupGap : 0);
            for (const row of rows) {
                const height = row.getBoundingClientRect().height;
                // Skip a row that cannot fit even as the first event in the card.
                if (heading + height > capacity) continue;
                if (spacing + height > remaining) return shown;
                shown.add(row);
                remaining -= spacing + height;
                spacing = rowGap;
            }
        }
        return shown;
    }

    function fit() {
        for (const menu of menus) {
            if (menu.scrollHeight > menu.clientHeight) menu.tabIndex = 0;
            else menu.removeAttribute("tabindex");
        }
        // Measure all cards before hiding rows, so resizing can reveal more events.
        for (const { dates, groups, more } of cards) {
            for (const date of dates) date.hidden = false;
            for (const { rows } of groups) {
                for (const row of rows) row.hidden = false;
            }
            more.textContent = "+0 more";
        }

        const visible = cards.map(visibleRows);
        cards.forEach(({ dates, groups, more }, index) => {
            const shown = visible[index];
            let total = 0;
            for (const { rows } of groups) {
                total += rows.length;
                for (const row of rows) row.hidden = !shown.has(row);
            }
            dates.forEach((date, group) => {
                date.hidden = !groups[group].rows.some(row => shown.has(row));
            });
            const hidden = total - shown.size;
            more.hidden = hidden === 0;
            more.textContent = hidden ? `+${hidden} more` : "";
        });
    }

    observeDisplayLayout(fit, [...cards.map(({ body }) => body), ...menus], signal);
}
