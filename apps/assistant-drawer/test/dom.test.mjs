// Tests DOM du drawer (mini-DOM Node, zéro dépendance) — node --test.
import test from "node:test";
import assert from "node:assert/strict";
import { installDom, createMemoryStorage } from "./mini-dom.mjs";

// Le module drawer n'accède au DOM qu'à l'appel de createAssistantDrawer :
// installer le mini-DOM avant est suffisant.
const { protoHasInnerHTML } = installDom();

import {
  createAssistantDrawer,
  MockAgentBridge,
  createLocalStorageKeyStore,
  API_KEY_WARNING,
} from "../dist/index.js";

const PROMPT = "crée un fichier notes.md avec un plan de projet";

function setup(hookMode = "auto-yes") {
  const root = document.createElement("div");
  const storage = createMemoryStorage();
  const keyStore = createLocalStorageKeyStore(storage);
  const bridge = new MockAgentBridge();
  const confirms = [];
  const pendingApprovals = [];
  const handle = createAssistantDrawer(
    root,
    { appId: "assistant", agent: bridge },
    {
      keyStore,
      onConfirmRequested: (pending, approve) => {
        confirms.push(pending);
        if (hookMode === "auto-yes") approve(true);
        else if (hookMode === "auto-no") approve(false);
        else pendingApprovals.push({ pending, approve });
      },
    },
  );
  return { root, storage, keyStore, bridge, handle, confirms, pendingApprovals };
}

test("le mini-DOM n'expose pas innerHTML (règle textContent §5.10.1)", () => {
  assert.equal(protoHasInnerHTML, false);
});

test("drawer : envoi prompt → outil repliable → confirmation (rôle shell) → résultat + journal", () => {
  const { root, handle, confirms } = setup("auto-yes");
  const d = handle.element;
  assert.equal(d.getAttribute("data-state"), "idle");
  assert.equal(d.getAttribute("data-view"), "chat");
  assert.equal(d.querySelector(".ad-state").textContent, "prêt");
  assert.ok(d.querySelector(".ad-empty"), "état initial vide");

  const input = d.querySelector(".ad-input");
  input.value = PROMPT;
  d.querySelector(".ad-send").click();

  // le hook (rôle shell) a reçu la demande de confirmation et a autorisé
  assert.equal(confirms.length, 1);
  assert.equal(confirms[0].tool, "fs.write");
  assert.equal(confirms[0].effect, "mutating");
  assert.equal(confirms[0].args.path, "/home/user/notes.md");
  assert.equal(handle.controller.snapshot().runState, "idle");
  assert.equal(input.value, "", "champ vidé après envoi");

  // fil
  const users = d.querySelectorAll(".ad-user");
  assert.equal(users.length, 1);
  assert.ok(users[0].textContent.includes(PROMPT));
  const assistantText = d
    .querySelectorAll(".ad-assistant")
    .map((n) => n.querySelector(".ad-text").textContent)
    .join("\n");
  assert.ok(assistantText.includes("Je vais créer le fichier /home/user/notes.md."));
  assert.ok(assistantText.includes("C'est fait — fs.write : /home/user/notes.md (30 octets)."));

  // bloc outil repliable : replié par défaut, appel + résultat lisibles
  const details = d.querySelectorAll(".ad-tool");
  assert.equal(details.length, 1);
  assert.equal(details[0].open, false);
  const summaryText = details[0].querySelector(".ad-tool-summary").textContent;
  assert.ok(summaryText.includes("fs.write"));
  assert.ok(summaryText.includes("ok"));
  assert.ok(summaryText.includes("#1"));
  assert.ok(details[0].querySelector(".ad-tool-args").textContent.includes('"path": "/home/user/notes.md"'));
  const res = details[0].querySelector(".ad-tool-result");
  assert.ok(res, "résultat présent dans le bloc");
  assert.ok(res.textContent.includes('"ok": true'));
  assert.ok(res.textContent.includes('"bytes": 30'));

  // déplier → état persistant après re-rendu
  details[0].setAttribute("open", "");
  details[0].dispatchEvent("toggle");
  assert.equal(
    handle.controller.snapshot().thread.find((i) => i.kind === "tool").open,
    true,
  );
  assert.equal(d.querySelectorAll(".ad-tool")[0].open, true, "reste déplié après re-rendu");
  // replier
  const d2 = d.querySelectorAll(".ad-tool")[0];
  d2.removeAttribute("open");
  d2.dispatchEvent("toggle");
  assert.equal(
    handle.controller.snapshot().thread.find((i) => i.kind === "tool").open,
    false,
  );

  // onglet Journal : entrée d'audit visible
  d.querySelector(".ad-tab-audit").click();
  assert.equal(d.getAttribute("data-view"), "audit");
  const rows = d.querySelectorAll(".ad-audit-row");
  assert.equal(rows.length, 1);
  const rowText = rows[0].textContent;
  assert.ok(rowText.includes("#1"));
  assert.ok(rowText.includes("fs.write"));
  assert.ok(rowText.includes("confirmed"));
  assert.ok(rowText.includes("ok"));
  assert.ok(rowText.includes("/home/user/notes.md"));
  assert.ok(rowText.includes("sha256:"));
  // retour conversation
  d.querySelector(".ad-tab-chat").click();
  assert.equal(d.getAttribute("data-view"), "chat");
  handle.unmount();
  assert.equal(root.children.length, 0, "unmount retire le drawer");
});

test("drawer : refus → statut échec, audit denied, message final", () => {
  const { handle } = setup("auto-no");
  const d = handle.element;
  d.querySelector(".ad-input").value = PROMPT;
  d.querySelector(".ad-send").click();
  assert.equal(handle.controller.snapshot().lastDone.reason, "final");
  const summary = d.querySelector(".ad-tool-summary").textContent;
  assert.ok(summary.includes("échec"), `summary: ${summary}`);
  const res = d.querySelector(".ad-tool-result").textContent;
  assert.ok(res.includes('"ok": false'));
  const finalText = d
    .querySelectorAll(".ad-assistant")
    .map((n) => n.querySelector(".ad-text").textContent)
    .join("\n");
  assert.ok(finalText.includes("Action refusée (TOOL_DENIED)"));
  d.querySelector(".ad-tab-audit").click();
  const rows = d.querySelectorAll(".ad-audit-row");
  assert.equal(rows.length, 1);
  assert.ok(rows[0].textContent.includes("denied"));
  assert.ok(rows[0].textContent.includes("TOOL_DENIED"));
  handle.unmount();
});

test("drawer : attente de confirmation (rôle shell) puis annulation", () => {
  const { handle, pendingApprovals } = setup("manual");
  const d = handle.element;
  d.querySelector(".ad-input").value = PROMPT;
  d.querySelector(".ad-send").click();

  // état « confirmation requise » visible, bouton Annuler actif, Envoyer désactivé
  assert.equal(d.getAttribute("data-state"), "awaiting_confirm");
  assert.equal(d.querySelector(".ad-state").textContent, "confirmation requise");
  const banner = d.querySelector(".ad-confirm-banner");
  assert.equal(banner.getAttribute("data-active"), "true");
  assert.ok(banner.textContent.includes("fs.write"));
  assert.ok(banner.textContent.includes("mutating"));
  assert.ok(banner.textContent.includes("shell"));
  assert.equal(d.querySelector(".ad-send").hasAttribute("disabled"), true);
  assert.equal(d.querySelector(".ad-cancel").hasAttribute("disabled"), false);
  assert.ok(d.querySelector(".ad-tool-summary").textContent.includes("confirmation requise"));
  // aucune écriture tant que le shell n'a pas répondu
  assert.equal(pendingApprovals.length, 1);
  assert.equal(handle.controller.snapshot().audit.length, 0);

  // clic Annuler → annulation du tour
  d.querySelector(".ad-cancel").click();
  assert.equal(handle.controller.snapshot().lastDone.reason, "cancelled");
  assert.equal(d.getAttribute("data-state"), "idle");
  assert.equal(d.querySelector(".ad-state").textContent, "prêt");
  assert.equal(banner.getAttribute("data-active"), null);
  assert.equal(d.querySelector(".ad-cancel").hasAttribute("disabled"), true);
  assert.equal(d.querySelector(".ad-send").hasAttribute("disabled"), false);
  assert.ok(
    handle.controller
      .snapshot()
      .thread.some((i) => i.kind === "notice" && i.text === "Tour annulé."),
  );
  handle.unmount();
});

test("drawer : indicateur de streaming et tokens", () => {
  const { handle } = setup("auto-yes");
  const d = handle.element;
  const c = handle.controller;
  c.handleEvent("agent.step", { session: "main", turn: 1 });
  assert.equal(d.getAttribute("data-streaming"), "true");
  assert.equal(d.querySelector(".ad-state").textContent, "réflexion…");
  assert.equal(d.querySelector(".ad-stream-dot").getAttribute("data-active"), "true");
  c.handleEvent("agent.token", { session: "main", delta: "Bon" });
  c.handleEvent("agent.token", { session: "main", delta: "jour" });
  const streamingText = d
    .querySelectorAll(".ad-assistant")
    .map((n) => n.querySelector(".ad-text").textContent)
    .join("");
  assert.equal(streamingText, "Bonjour");
  assert.equal(d.querySelectorAll(".ad-streaming").length, 1, "point de streaming dans le message");
  c.handleEvent("agent.done", { session: "main", reason: "final", turns: 1 });
  assert.equal(d.getAttribute("data-streaming"), "false");
  assert.equal(d.querySelector(".ad-state").textContent, "prêt");
  assert.equal(d.querySelectorAll(".ad-streaming").length, 0);
  handle.unmount();
});

test("drawer : réglages, avertissement clé, consentement et oubli", () => {
  const { handle, storage } = setup("auto-yes");
  const d = handle.element;
  d.querySelector(".ad-tab-settings").click();
  assert.equal(d.getAttribute("data-view"), "settings");

  const warning = d.querySelector(".ad-warning");
  assert.equal(warning.textContent, API_KEY_WARNING);

  const provider = d.querySelector(".ad-provider");
  provider.value = "openai_compat";
  provider.dispatchEvent("change");
  const keyInput = d.querySelector(".ad-api-key");
  assert.equal(keyInput.getAttribute("type"), "password");
  keyInput.value = "sk-cle-test-9999";
  const consent = d.querySelector(".ad-consent-checkbox");
  assert.equal(consent.checked, false);

  // sans consentement : refus clair, rien dans localStorage
  d.querySelector(".ad-save-settings").click();
  assert.ok(d.querySelector(".ad-settings-status").textContent.startsWith("erreur"));
  assert.equal(storage.getItem("webos.llm_key.openai_compat"), null);

  // avec consentement : stockée sous webos.llm_key.openai_compat, masquée
  consent.checked = true;
  d.querySelector(".ad-save-settings").click();
  assert.equal(storage.getItem("webos.llm_key.openai_compat"), "sk-cle-test-9999");
  assert.equal(d.querySelector(".ad-settings-status").textContent.includes("clé stockée localement"), true);
  assert.ok(d.querySelector(".ad-key-masked").textContent.includes("••••9999"));
  assert.equal(keyInput.value, "", "le champ clé est vidé après enregistrement");
  assert.equal(d.textContent.includes("sk-cle-test-9999"), false, "clé jamais affichée en clair");

  // oublier la clé
  d.querySelector(".ad-forget-key").click();
  assert.equal(storage.getItem("webos.llm_key.openai_compat"), null);
  assert.ok(d.querySelector(".ad-key-masked").textContent.includes("aucune clé enregistrée"));
  handle.unmount();
});

test("drawer : les données dangereuses restent du texte (jamais de HTML)", () => {
  const { handle } = setup("auto-yes");
  const d = handle.element;
  const payload = '<img src=x onerror="alert(1)"><script>alert(2)</script>';
  d.querySelector(".ad-input").value = payload;
  d.querySelector(".ad-send").click();
  assert.equal(d.querySelectorAll("img").length, 0);
  assert.equal(d.querySelectorAll("script").length, 0);
  const userText = d.querySelector(".ad-user").textContent;
  assert.ok(userText.includes(payload), "le texte brut est affiché tel quel");
  handle.unmount();
});
