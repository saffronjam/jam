"use strict";

const byId = id => document.getElementById(id);
const { id, revision, platforms, decisions } = JSON.parse(byId("review").textContent);
const sides = Object.keys(platforms);
const storageKey = id + "/" + revision;
const topic = byId("topic");
const example = byId("example");
const keep = byId("keep");
const comment = byId("comment");
const remaining = byId("remaining");
const file = byId("file");
const panels = document.querySelectorAll("main section");
const answers = new Map(decisions.map(item => [item.id, { keep: null, comment: "" }]));
let current;

function notice(message) {
  byId("notice").textContent = message;
  byId("notice").hidden = !message;
}

keep.add(new Option("Choose…", ""));
for (const [i, platform] of sides.entries()) {
  const name = platforms[platform];
  panels[i].querySelector("span").textContent = name;
  keep.add(new Option((i === 0 ? "A · " : "B · ") + name, platform));
}
keep.add(new Option("Leave both as-is", "unchanged"));
for (const decision of decisions) topic.add(new Option(decision.title, decision.id));

function progress() {
  let left = 0;
  for (const option of topic.options) {
    const answered = answers.get(option.value).keep !== null;
    option.text = decisions[option.index].title + (answered ? "  ✓" : "");
    if (!answered) left++;
  }
  remaining.textContent = left ? left + " left →" : "All decided";
  remaining.disabled = !left;
}

function showPair() {
  const key = example.value;
  for (const [i, platform] of sides.entries()) {
    const link = panels[i].querySelector("a");
    const image = link.querySelector("img");
    link.href = "../" + platform + "/" + key.replace(".", "/") + ".png";
    image.alt = platforms[platform] + " · " + key;
    image.src = link.href;
  }
}

function showDecision(index) {
  const navigating = current && current !== decisions[index];
  current = decisions[index];
  topic.selectedIndex = index;
  byId("position").textContent = (index + 1) + " / " + decisions.length;
  byId("previous").disabled = index === 0;
  byId("next").disabled = index === decisions.length - 1;
  panels[0].querySelector("p").textContent = current.a;
  panels[1].querySelector("p").textContent = current.b;
  example.replaceChildren();
  for (const key of current.cases) {
    const label = key.split(".")[1].replaceAll("-", " ");
    example.add(new Option("View · " + label[0].toUpperCase() + label.slice(1), key));
  }
  example.hidden = current.cases.length === 1;
  showPair();
  const answer = answers.get(current.id);
  keep.value = answer.keep || "";
  comment.value = answer.comment;
  comment.scrollTop = 0;
  if (navigating && window.scrollY > 0) window.scrollTo(0, 0);
  if (location.hash !== "#" + current.id) history.replaceState(null, "", "#" + current.id);
}

topic.onchange = () => showDecision(topic.selectedIndex);
example.onchange = showPair;
byId("previous").onclick = () => showDecision(topic.selectedIndex - 1);
byId("next").onclick = () => showDecision(topic.selectedIndex + 1);
remaining.onclick = () => {
  for (let step = 1; step <= decisions.length; step++) {
    const index = (topic.selectedIndex + step) % decisions.length;
    if (!answers.get(decisions[index].id).keep) return showDecision(index);
  }
};

function snapshot() {
  return {
    review: id, revision, platforms,
    answers: decisions.map(item => ({ ...item, ...answers.get(item.id) }))
  };
}

function persist() {
  try {
    localStorage.setItem(storageKey, JSON.stringify(snapshot()));
    notice("");
  } catch {
    notice("Local drafts are unavailable. Use Save answers before leaving.");
  }
}

function edit() {
  answers.set(current.id, { keep: keep.value || null, comment: comment.value });
  persist();
}

keep.onchange = () => { edit(); progress(); };
comment.oninput = edit;

byId("save").onclick = () => {
  const blob = new Blob([JSON.stringify(snapshot(), null, 2) + "\n"], { type: "application/json" });
  const link = document.createElement("a");
  link.download = id + ".json";
  link.href = URL.createObjectURL(blob);
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
};

// Validate the full file before replacing a draft. Only choices and comments are imported.
function restore(text, importing) {
  const saved = JSON.parse(text);
  if (saved.review !== id || saved.revision !== revision
      || JSON.stringify(saved.platforms) !== JSON.stringify(platforms) || !Array.isArray(saved.answers)
      || saved.answers.length !== decisions.length) throw new Error("Different review");
  const incoming = new Map();
  for (const { id, keep, comment } of saved.answers) {
    if (!answers.has(id) || incoming.has(id) || typeof comment !== "string"
        || ![null, ...sides, "unchanged"].includes(keep)) throw new Error("Invalid answer");
    incoming.set(id, { keep, comment });
  }
  if (importing && [...answers.values()].some(a => a.keep || a.comment)
      && !confirm("Replace the current draft with the loaded answers?")) return;
  for (const [key, answer] of incoming) answers.set(key, answer);
  if (importing) {
    persist();
    progress();
    showDecision(topic.selectedIndex);
  }
}

byId("load").onclick = () => file.click();
file.onchange = async () => {
  if (!file.files.length) return;
  try {
    restore(await file.files[0].text(), true);
  } catch {
    notice("Could not load this file. Choose the answers JSON for this review.");
  } finally {
    file.value = "";
  }
};

try {
  const draft = localStorage.getItem(storageKey);
  if (draft) restore(draft, false);
} catch {
  notice("Could not restore a local draft. Use Load answers to reopen a saved file.");
}
progress();
showDecision(Math.max(0, decisions.findIndex(item => item.id === location.hash.slice(1))));
