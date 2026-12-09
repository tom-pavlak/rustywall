function observeDisplayLayout(layout, elements, signal) {
    let frame;
    function schedule() {
        if (signal.aborted || frame !== undefined) return;
        frame = requestAnimationFrame(() => {
            frame = undefined;
            layout();
        });
    }

    layout();
    document.fonts?.ready.then(schedule);
    if (typeof ResizeObserver === "function") {
        const observer = new ResizeObserver(schedule);
        for (const element of elements) observer.observe(element);
        signal.addEventListener("abort", () => observer.disconnect(), { once: true });
    } else {
        window.addEventListener("resize", schedule, { signal });
    }
    signal.addEventListener("abort", () => {
        if (frame !== undefined) cancelAnimationFrame(frame);
    }, { once: true });
}
