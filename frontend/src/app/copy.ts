export async function copy(text: string) {
    if (navigator.clipboard) return navigator.clipboard.writeText(text);
    // Plain HTTP on the LAN does not expose the asynchronous Clipboard API.
    const previous = document.activeElement;
    const field = document.createElement('textarea');
    field.value = text;
    field.style.cssText = 'position:fixed;inset:0;opacity:0;pointer-events:none';
    document.body.append(field);
    try {
        field.select();
        if (!document.execCommand('copy')) throw new Error('copy failed');
    } finally {
        field.remove();
        if (previous instanceof HTMLElement) previous.focus({ preventScroll: true });
    }
}
