let socket;
let pending = [];
const recentMessages = new Map();
const DEDUPLICATION_WINDOW_MS = 1500;
const MAX_RECENT_MESSAGES = 2000;

function isDuplicate(message) {
  if (message.type !== "danmaku") return false;

  const now = Date.now();
  for (const [key, timestamp] of recentMessages) {
    if (now - timestamp > DEDUPLICATION_WINDOW_MS) recentMessages.delete(key);
  }

  const idKey = message.id ? `id:${message.id}` : null;
  const contentKey = [
    "content",
    message.room_id,
    message.user_name || "",
    message.content || ""
  ].join("\u0000");
  if ((idKey && recentMessages.has(idKey)) || recentMessages.has(contentKey)) return true;

  if (idKey) recentMessages.set(idKey, now);
  recentMessages.set(contentKey, now);
  while (recentMessages.size > MAX_RECENT_MESSAGES) {
    recentMessages.delete(recentMessages.keys().next().value);
  }
  return false;
}

function connect() {
  if (socket && (socket.readyState === WebSocket.OPEN || socket.readyState === WebSocket.CONNECTING)) return;
  socket = new WebSocket("ws://127.0.0.1:17321");
  socket.onopen = () => {
    for (const message of pending.splice(0)) socket.send(JSON.stringify(message));
  };
  socket.onclose = () => setTimeout(connect, 1500);
  socket.onerror = () => socket.close();
}

browser.runtime.onMessage.addListener(message => {
  if (!message || !["connected", "danmaku"].includes(message.type)) return;
  if (isDuplicate(message)) return;
  connect();
  if (socket && socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify(message));
  else {
    pending.push(message);
    if (pending.length > 100) pending.shift();
  }
});

connect();
