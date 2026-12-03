function fitEventTitles(calendar, signal) {
    if (calendar.dataset.wrapEventTitles === undefined) return;
    const grid = calendar.querySelector(".calendar-grid");
    const weeks = Array.from(grid.querySelectorAll(".week-events"), events => {
        const days = new Map();
        for (const event of events.children) {
            if (event.hasAttribute("data-event-span")) continue;
            const column = event.style.gridColumnStart;
            if (!days.has(column)) days.set(column, []);
            days.get(column).push({
                event,
                title: event.querySelector(".event-title"),
                slot: Number(event.style.gridRowStart),
            });
        }
        return { events, days };
    });

    function fit({ events, days }) {
        const height = events.getBoundingClientRect().height;
        if (!height || !days.size) return [];

        const style = getComputedStyle(events);
        const slotHeight = parseFloat(style.gridAutoRows);
        const eventStyle = getComputedStyle(events.firstElementChild);
        const lineHeight = parseFloat(eventStyle.lineHeight);
        const gap = parseFloat(eventStyle.marginBlockEnd);
        const wrappedSlot = Math.max(slotHeight, Math.ceil(2 * lineHeight + gap));
        const extraHeight = wrappedSlot - slotHeight;
        const padding = parseFloat(style.paddingBlockStart) + parseFloat(style.paddingBlockEnd);
        const placements = [];

        for (const day of days.values()) {
            // The server places single-day events below the spans in their column.
            // Use the space after that day's last slot without resizing shared rows.
            const space = height - padding - day.at(-1).slot * slotHeight;
            let offset = 0;
            for (const { event, title } of day) {
                const wraps = offset + extraHeight <= space &&
                    title.clientWidth > 0 && title.scrollWidth > title.clientWidth;
                if (offset || wraps) placements.push({ event, offset, height: wraps ? wrappedSlot - gap : null });
                if (wraps) offset += extraHeight;
            }
        }

        return placements;
    }

    // A board setting or another region can change while this calendar stays mounted.
    let placements = Array.from(grid.querySelectorAll(".event"), event => ({ event }));
    function layout() {
        for (const { event } of placements) {
            event.style.removeProperty("margin-block-start");
            event.style.removeProperty("--wrapped-event-height");
            event.removeAttribute("data-title-wrapped");
        }

        placements = weeks.flatMap(fit);
        for (const { event, offset, height } of placements) {
            if (offset) event.style.marginBlockStart = `${offset}px`;
            if (height !== null) {
                event.style.setProperty("--wrapped-event-height", `${height}px`);
                event.setAttribute("data-title-wrapped", "");
            }
        }
    }

    observeDisplayLayout(layout, [calendar, grid], signal);
}
