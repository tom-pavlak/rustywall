for (const form of document.querySelectorAll(".countdown-appearance-form")) {
    const name = form.elements.namedItem("display_name");
    const emoji = form.elements.namedItem("emoji");
    const previewTitle = form.querySelector(".countdown-title");
    const previewEmoji = form.querySelector(".countdown-emoji");

    form.addEventListener("input", () => {
        const title = name.value.trim() || form.dataset.eventTitle;
        previewTitle.textContent = title;
        previewTitle.title = title;
        previewEmoji.textContent = emoji.value.trim();
        previewEmoji.hidden = !previewEmoji.textContent;
    });
}
