(() => {
  const tell = (message) => window.ipc.postMessage(JSON.stringify(message));

  const post = window.postMessage.bind(window);
  window.postMessage = (message, ...rest) => {
    if (message && message.type) tell(message);
    return post(message, ...rest);
  };

  window.yutuNeedsPerson = () => tell({ type: "yutu-needs-person" });
  new MutationObserver((_, observer) => {
    const widget = document.querySelector(".cf-turnstile");
    if (!widget) return;
    widget.dataset.beforeInteractiveCallback = "yutuNeedsPerson";
    observer.disconnect();
  }).observe(document, { childList: true, subtree: true });
})();
