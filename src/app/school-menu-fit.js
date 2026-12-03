function fitSchoolMenus(board, footer, signal) {
    if (!footer?.querySelector(".school-menu-week")) return;
    const header = board.querySelector(".board-header");
    const calendar = board.querySelector(".calendar-viewport");
    const grid = calendar?.querySelector(".calendar-grid");
    const content = footer.querySelector(".school-menu-content");
    const alignWithCalendar = grid && !board.classList.contains("board-with-sidebar");
    const week = calendar?.querySelector(".week");
    const calendarWeekdays = calendar?.querySelector(".weekdays");
    const weekdays = footer.querySelector(".school-menu-weekdays");
    const schools = Array.from(footer.querySelectorAll(".school-menu-school"));
    const notice = footer.querySelector(".school-menu-overflow");

    function fit() {
        footer.hidden = false;
        const boardStyle = getComputedStyle(board);
        const height = board.clientHeight - parseFloat(boardStyle.paddingTop) - parseFloat(boardStyle.paddingBottom);
        const gap = parseFloat(boardStyle.rowGap);
        const remaining = height - header.offsetHeight - 2 * gap;

        const agendaMinimum = Math.max(0, remaining) * 0.65;
        if (!weekdays) {
            const contentMinimum = grid ? Math.min(240, Math.max(0, remaining) / 2) : agendaMinimum;
            footer.style.maxBlockSize = `${Math.max(0, remaining - contentMinimum)}px`;
            const scrolls = footer.scrollHeight > footer.clientHeight;
            footer.classList.toggle("school-meals-scroll", scrolls);
            if (scrolls) footer.tabIndex = 0;
            else footer.removeAttribute("tabindex");
            return;
        }

        weekdays.hidden = false;
        for (const school of schools) school.hidden = false;
        const contentMinimum = grid
            ? Math.max(240, parseFloat(getComputedStyle(week).minBlockSize) + calendarWeekdays.offsetHeight + 2)
            : agendaMinimum;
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

    function layout() {
        if (alignWithCalendar) {
            // Follow the rendered grid when the viewport scrolls or gains a scrollbar.
            content.style.setProperty("--school-grid-width", `${grid.getBoundingClientRect().width}px`);
        } else {
            content.style.removeProperty("--school-grid-width");
            content.style.transform = "";
        }
        if (grid) content.style.setProperty("--school-menu-day-gutter", getComputedStyle(grid).getPropertyValue("--day-gutter"));
        fit();
        if (alignWithCalendar) syncScroll();
    }

    if (alignWithCalendar) calendar.addEventListener("scroll", syncScroll, { passive: true, signal });
    observeDisplayLayout(layout, grid ? [board, header, grid] : [board, header], signal);
}
