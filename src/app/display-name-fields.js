(() => {
    const filter = document.getElementById("display-name-filter");
    filter.elements.name_source.addEventListener("change", () => {
        filter.elements.name_q.value = "";
        filter.requestSubmit();
    });

    const fields = document.getElementById("display-name-fields");
    if (!fields) return;
    fields.addEventListener("input", ({ target }) => {
        if (target.matches("[data-display-name]")) {
            target.nextElementSibling.hidden = target.value.trim() === "";
        }
    });
    fields.addEventListener("click", ({ target }) => {
        const reset = target.closest("[data-reset-name]");
        if (!reset) return;
        const input = reset.previousElementSibling;
        input.value = "";
        input.dispatchEvent(new Event("input", { bubbles: true }));
        input.focus();
    });
})();
