function fitSidebar(sidebar, signal) {
    if (!sidebar) return;
    const content = sidebar.querySelector(".agenda-content");
    const modules = Array.from(content.children, section => ({
        section,
        heading: section.querySelector("h2"),
        body: section.querySelector(".agenda-body"),
        more: section.querySelector(".agenda-more"),
        dates: Array.from(section.querySelectorAll("[data-agenda-date]")),
        rows: Array.from(section.querySelectorAll("[data-agenda-row]")),
        total: Number(section.dataset.agendaTotal),
    }));
    const today = modules.find(module => module.section.dataset.agendaModule === "today");
    const primary = today ?? modules[0];
    const secondary = modules.find(module => module !== primary);

    function measure(module) {
        const top = module.section.getBoundingClientRect().top;
        const style = getComputedStyle(module.section);
        const paddingEnd = parseFloat(style.paddingBlockEnd);
        const heightThrough = element => element.getBoundingClientRect().bottom - top + paddingEnd;
        module.headingHeight = heightThrough(module.heading);
        module.bodyHeight = heightThrough(module.body);
        module.noticeHeight = module.more.getBoundingClientRect().height
            + parseFloat(style.rowGap);
        module.rowEnds = module.rows.map(heightThrough);
        module.minimum = module.total ? module.headingHeight + module.noticeHeight : module.bodyHeight;
    }

    function fit(module, space) {
        if (module.rows.length === module.total && module.bodyHeight <= space) {
            return { count: module.total, height: module.bodyHeight };
        }
        if (module.minimum > space) return null;

        const firstOverflow = module.rowEnds.findIndex(end => end + module.noticeHeight > space);
        const count = firstOverflow === -1 ? module.rows.length : firstOverflow;
        const height = (module.rowEnds[count - 1] ?? module.headingHeight) + module.noticeHeight;
        return { count, height };
    }

    function show(module, plan) {
        module.section.hidden = !plan;
        if (!plan) return;

        module.body.hidden = module.total > 0 && plan.count === 0;
        module.rows.forEach((row, index) => { row.hidden = index >= plan.count; });
        module.dates.forEach(date => {
            date.hidden = !date.querySelector("[data-agenda-row]:not([hidden])");
        });
        const remaining = module.total - plan.count;
        module.more.hidden = remaining === 0;
        if (remaining) module.more.textContent = `+${remaining} more`;
    }

    function layout() {
        for (const module of modules) {
            module.section.hidden = module.body.hidden = module.more.hidden = false;
            for (const row of module.rows) row.hidden = false;
            for (const date of module.dates) date.hidden = false;
        }

        for (const module of modules) measure(module);
        const space = sidebar.getBoundingClientRect().height;
        const gap = parseFloat(getComputedStyle(content).rowGap);
        const reserve = secondary ? secondary.minimum + gap : 0;
        // Keep space for an Upcoming summary when Today can still show an event.
        const first = primary.rowEnds[0] ?? primary.bodyHeight;
        const firstWithNotice = first + (primary.total > 1 ? primary.noticeHeight : 0);
        const budget = space - reserve >= firstWithNotice ? space - reserve : space;
        const primaryPlan = fit(primary, budget);
        const secondaryBudget = primaryPlan ? space - primaryPlan.height - gap : space;
        const secondaryPlan = secondary ? fit(secondary, secondaryBudget) : null;

        show(primary, primaryPlan);
        if (secondary) show(secondary, secondaryPlan);
    }

    observeDisplayLayout(layout, [sidebar], signal);
}
