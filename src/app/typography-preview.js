(() => {
    const form = document.getElementById("typography");
    const preview = form.querySelector(".typography-preview");
    const resetPercent = form.dataset.defaultScale;
    const controls = Array.from(form.querySelectorAll(".typography-control"), control => {
        const slider = control.querySelector("input");
        const output = control.querySelector("output");

        function update() {
            const percent = `${slider.value}%`;
            output.value = percent;
            slider.setAttribute("aria-valuetext", percent);
            preview.style.setProperty(slider.dataset.scaleProperty, slider.valueAsNumber / 100);
        }

        function reset() {
            slider.value = resetPercent;
            slider.dispatchEvent(new Event("input", { bubbles: true }));
        }

        slider.addEventListener("input", update);
        control.querySelector("[data-reset-scale]").addEventListener("click", reset);
        update();
        return { reset };
    });
    form.querySelector("[data-reset-all]").addEventListener("click", () => {
        for (const { reset } of controls) reset();
    });
})();
