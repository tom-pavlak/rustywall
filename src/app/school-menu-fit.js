function fitSchoolMenus(layout, calendar, signal) {
    const footer = layout.querySelector(".school-meals");
    if (!footer) return;
    const grid = calendar.querySelector(".calendar-grid");
    const content = footer.querySelector(".school-menu-content");
    const week = grid.querySelector(".week");
    const calendarWeekdays = grid.querySelector(".weekdays");
    const weekdays = footer.querySelector(".school-menu-weekdays");
    const schools = Array.from(footer.querySelectorAll(".school-menu-school"));
    const notice = footer.querySelector(".school-menu-overflow");

    function fit() {
        footer.hidden = false;
        const remaining = layout.clientHeight - parseFloat(getComputedStyle(layout).rowGap);

        if (!weekdays) {
            const contentMinimum = Math.min(240, Math.max(0, remaining) / 2);
            footer.style.maxBlockSize = `${Math.max(0, remaining - contentMinimum)}px`;
            const scrolls = footer.scrollHeight > footer.clientHeight;
            footer.classList.toggle("school-meals-scroll", scrolls);
            if (scrolls) footer.tabIndex = 0;
            else footer.removeAttribute("tabindex");
            return;
        }

        weekdays.hidden = false;
        for (const school of schools) school.hidden = false;
        const contentMinimum = Math.max(240, parseFloat(getComputedStyle(week).minBlockSize) + calendarWeekdays.offsetHeight + 2);
        const footerStyle = getComputedStyle(footer);
        const available = Math.min(parseFloat(footerStyle.maxBlockSize), remaining - contentMinimum);
        const rowGap = parseFloat(getComputedStyle(content).rowGap);
        const heights = schools.map(school => school.getBoundingClientRect().height + rowGap);
        let used = weekdays.getBoundingClientRect().height;

        if (used + heights.reduce((sum, row) => sum + row, 0) <= available) {
            notice.hidden = true;
            return;
        }

        notice.hidden = false;
        notice.textContent = `+${schools.length} more schools`;
        const noticeHeight = notice.getBoundingClientRect().height;
        let shown = 0;
        for (const row of heights) {
            if (used + row + rowGap + noticeHeight > available) break;
            used += row;
            shown++;
        }
        schools.forEach((school, index) => { school.hidden = index >= shown; });
        weekdays.hidden = shown === 0;
        const hidden = schools.length - shown;
        notice.textContent = shown === 0 ? "School menus need more display space." :
            `+${hidden} more ${hidden === 1 ? "school" : "schools"}`;
        footer.hidden = notice.getBoundingClientRect().height > available;
    }

    function syncScroll() {
        const offset = calendar.scrollLeft;
        content.style.transform = offset ? `translateX(${-offset}px)` : "";
    }

    function resize() {
        // Follow the rendered columns, including when the viewport gains a scrollbar.
        content.style.setProperty("--school-grid-width", `${grid.getBoundingClientRect().width}px`);
        content.style.setProperty("--school-menu-day-gutter", getComputedStyle(grid).getPropertyValue("--day-gutter"));
        fit();
        syncScroll();
    }

    calendar.addEventListener("scroll", syncScroll, { passive: true, signal });
    observeDisplayLayout(resize, [layout, grid], signal);
}
