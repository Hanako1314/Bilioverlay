(() => {
  const roomId = Number(location.pathname.split("/").filter(Boolean)[0]);
  if (!Number.isSafeInteger(roomId) || roomId <= 0) return;

  const seen = new WeakSet();
  const recentMessages = new Map();
  let counter = 0;
  const clean = element => element?.textContent?.replace(/\s+/g, " ").trim() || "";
  // Generic `.chat-item` also matches gift controls and tooltips.
  const itemSelector = ".danmaku-item, .chat-item-danmaku";
  const userSelector = [
    ".danmaku-item-user", ".chat-item-danmaku-name", ".user-name",
    ".danmaku-name", ".chat-item-name", ".username", "[data-uname]"
  ].join(", ");
  const contentSelector = [
    ".danmaku-item-content", ".chat-item-danmaku-content", ".danmaku-item-right",
    ".danmaku-content", ".chat-item-content", ".text"
  ].join(", ");

  function firstAttribute(elements, names) {
    for (const element of elements) {
      if (!element) continue;
      for (const name of names) {
        const value = element.getAttribute(name)?.trim();
        if (value) return value;
      }
    }
    return "";
  }

  function extractUser(node, userNode) {
    const userName = (firstAttribute(
      [node, userNode],
      ["data-uname", "data-user-name", "data-username", "title"]
    ) || clean(userNode)).replace(/\s*[：:]\s*$/, "").trim();
    const rawUserId = firstAttribute([node, userNode], ["data-uid", "data-user-id"]);
    const userId = /^\d+$/.test(rawUserId) ? Number(rawUserId) : undefined;
    return {
      userName,
      userId: Number.isSafeInteger(userId) && userId > 0 ? userId : undefined
    };
  }

  function publish(node) {
    if (!(node instanceof Element) || seen.has(node)) return;
    if (!node.matches(itemSelector)) return;
    // Ignore a wrapper containing several message rows; its text would merge messages.
    if (node.querySelector(itemSelector)) return;
    const userNode = node.querySelector(userSelector);
    const contentNode = node.querySelector(contentSelector);
    let content = clean(contentNode);
    if (!content) {
      const copy = node.cloneNode(true);
      copy.querySelectorAll(`${userSelector}, .time, .danmaku-item-time, .timestamp, .avatar, img`)
        .forEach(element => element.remove());
      content = clean(copy);
      const userNameText = clean(userNode);
      if (userNameText) content = content.replace(userNameText, "").replace(/^\s*[：:]\s*/, "").trim();
    }
    if (!content || content.length > 120) return;
    seen.add(node);
    const { userName, userId } = extractUser(node, userNode);
    const fingerprint = `${userName}\u0000${content}`;
    const now = Date.now();
    for (const [key, timestamp] of recentMessages) {
      if (now - timestamp > 1500) recentMessages.delete(key);
    }
    if (recentMessages.has(fingerprint)) return;
    recentMessages.set(fingerprint, now);
    browser.runtime.sendMessage({
      type: "danmaku",
      room_id: roomId,
      id: `${roomId}-${Date.now()}-${counter++}`,
      user_id: userId,
      user_name: userName || undefined,
      content
    }).catch(() => {});
  }

  function scan(root = document) {
    root.querySelectorAll?.(itemSelector).forEach(publish);
  }

  browser.runtime.sendMessage({ type: "connected", room_id: roomId }).catch(() => {});
  new MutationObserver(records => {
    for (const record of records) {
      for (const node of record.addedNodes) {
        if (node instanceof Element) {
          publish(node);
          scan(node);
        }
      }
    }
  }).observe(document.documentElement, { childList: true, subtree: true });
})();
