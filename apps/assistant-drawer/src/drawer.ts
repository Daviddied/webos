/**
 * AssistantDrawer — vue DOM du panneau assistant (drawer) conforme §5.10.1.
 *
 *  - fil de conversation, streaming (`agent.token`), indicateur d'état ;
 *  - blocs d'outils repliables `<details>` montrant l'appel et le résultat ;
 *  - bouton « Annuler » (`agent_cancel`) ;
 *  - onglet « Journal » (entrées `agent.audit`) ;
 *  - réglages provider/modèle/base_url + clé API masquée, avertissement clair
 *    et consentement explicite avant stockage (`CredentialStore`).
 *
 * Sécurité : TOUTE donnée dynamique (texte agent, args, résultats, audit,
 * sortie d'outil) est insérée via `textContent` — jamais `innerHTML`
 * (§5.10.1 « règle de sécurité UI »). Ce panneau n'appelle JAMAIS
 * `agent.confirm` : le dialogue modal appartient au shell (§5.10.1, F-16) ;
 * le drawer affiche l'état « confirmation requise » et peut exposer le
 * bricoleur `onConfirmRequested` uniquement pour la démo.
 */

import {
  API_KEY_WARNING,
  createLocalStorageKeyStore,
  type CredentialStore,
} from "./keys.js";
import { AssistantController, stateLabel, type ThreadItem } from "./controller.js";
import type { AgentBridge, AgentEventTopicName, AssistantAppContext, ProviderId } from "./types.js";

export interface DrawerOptions {
  session?: string;
  provider?: ProviderId;
  model?: string;
  baseUrl?: string;
  keyStore?: CredentialStore;
  onClose?: () => void;
  /**
   * Crochet de démonstration : en production, le shell rend le dialogue modal
   * et appelle lui-même `agent.confirm` (0x53). Permet à `demo.html`/tests de
   * jouer le rôle du shell.
   */
  onConfirmRequested?: (
    pending: { callId: number; tool: string; args: unknown; effect: string },
    approve: (approved: boolean) => void,
  ) => void;
}

export interface DrawerHandle {
  /** Élément racine du drawer (enfant ajouté à `root`). */
  element: HTMLElement;
  /** Contrôleur (état pur) pour inspection/tests. */
  controller: AssistantController;
  /** Re-rend la vue. */
  refresh(): void;
  /** Démonte le drawer et désabonne le contrôleur. */
  unmount(): void;
}

type Child = Node | string | null | undefined | false;

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    if (typeof child === "string") {
      node.appendChild(document.createTextNode(child));
    } else {
      node.appendChild(child);
    }
  }
  return node;
}

function clear(node: HTMLElement): void {
  node.textContent = "";
}

function jsonPretty(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2) ?? "null";
  } catch {
    return String(value);
  }
}

function toolStatusLabel(status: Extract<ThreadItem, { kind: "tool" }>["status"]): string {
  switch (status) {
    case "pending":
      return "…";
    case "awaiting_confirm":
      return "confirmation requise";
    case "ok":
      return "ok";
    case "error":
      return "échec";
    case "denied":
      return "refusé";
    default:
      return status;
  }
}

function defaultKeyStore(): CredentialStore | undefined {
  try {
    const storage = (globalThis as any).localStorage;
    if (storage) return createLocalStorageKeyStore(storage);
  } catch {
    /* localStorage indisponible : pas de stockage de clé */
  }
  return undefined;
}

export function createAssistantDrawer(
  root: HTMLElement,
  ctx: AssistantAppContext,
  options: DrawerOptions = {},
): DrawerHandle {
  const bridge = ctx.agent as unknown as AgentBridge;
  const keyStore = options.keyStore ?? defaultKeyStore();
  const controller = new AssistantController(bridge, {
    session: options.session ?? "main",
    provider: options.provider ?? "mock",
    model: options.model,
    baseUrl: options.baseUrl,
    keyStore,
  });

  let view: "chat" | "audit" | "settings" = "chat";
  let auditLoaded = false;
  let lastConfirmCallId: number | null = null;

  // ---- structure persistante ----
  const drawer = el("aside", "assistant-drawer");
  drawer.setAttribute("role", "complementary");
  drawer.setAttribute("aria-label", "Assistant");

  const stateEl = el("span", "ad-state", "prêt");
  const streamDot = el("span", "ad-stream-dot", "●");
  streamDot.setAttribute("aria-label", "streaming en cours");
  const tabChat = el("button", "ad-tab ad-tab-chat ad-tab-active", "Conversation");
  tabChat.setAttribute("type", "button");
  const tabAudit = el("button", "ad-tab ad-tab-audit", "Journal");
  tabAudit.setAttribute("type", "button");
  const tabSettings = el("button", "ad-tab ad-tab-settings", "Réglages");
  tabSettings.setAttribute("type", "button");
  const header = el(
    "div",
    "ad-header",
    el("span", "ad-title", "Assistant"),
    stateEl,
    streamDot,
    tabChat,
    tabAudit,
    tabSettings,
  );
  if (options.onClose) {
    const closeBtn = el("button", "ad-close", "×");
    closeBtn.setAttribute("type", "button");
    closeBtn.setAttribute("aria-label", "Fermer le panneau assistant");
    closeBtn.addEventListener("click", () => options.onClose?.());
    header.appendChild(closeBtn);
  }

  const confirmBanner = el("div", "ad-confirm-banner");
  confirmBanner.setAttribute("role", "status");

  const threadEl = el("div", "ad-thread");
  threadEl.setAttribute("role", "log");
  threadEl.setAttribute("aria-live", "polite");

  const auditEl = el("div", "ad-audit");

  // -- réglages (éléments persistants : la saisie n'est jamais écrasée) --
  const providerSelect = el("select", "ad-provider");
  const optMock = el("option", undefined, "mock (hors-ligne)");
  optMock.setAttribute("value", "mock");
  const optOpenai = el("option", undefined, "openai_compat (clé API)");
  optOpenai.setAttribute("value", "openai_compat");
  providerSelect.appendChild(optMock);
  providerSelect.appendChild(optOpenai);

  const modelInput = el("input", "ad-model");
  modelInput.setAttribute("type", "text");
  modelInput.setAttribute("placeholder", "gpt-4o-mini");
  modelInput.setAttribute("aria-label", "Modèle");
  const baseUrlInput = el("input", "ad-base-url");
  baseUrlInput.setAttribute("type", "url");
  baseUrlInput.setAttribute("placeholder", "https://api.openai.com/v1");
  baseUrlInput.setAttribute("aria-label", "Base URL");
  const keyInput = el("input", "ad-api-key");
  keyInput.setAttribute("type", "password");
  keyInput.setAttribute("autocomplete", "off");
  keyInput.setAttribute("placeholder", "clé API (jamais affichée en clair)");
  keyInput.setAttribute("aria-label", "Clé API");
  const warningEl = el("p", "ad-warning", API_KEY_WARNING);
  const consentLabel = el("label", "ad-consent");
  const consentCheckbox = el("input", "ad-consent-checkbox");
  consentCheckbox.setAttribute("type", "checkbox");
  consentLabel.appendChild(consentCheckbox);
  consentLabel.appendChild(document.createTextNode(" J'ai compris l'avertissement (stockage local uniquement)"));
  const keyMaskedEl = el("span", "ad-key-masked", "");
  const saveSettingsBtn = el("button", "ad-save-settings", "Enregistrer");
  saveSettingsBtn.setAttribute("type", "button");
  const forgetKeyBtn = el("button", "ad-forget-key", "Oublier la clé");
  forgetKeyBtn.setAttribute("type", "button");
  const settingsStatus = el("span", "ad-settings-status", "");

  const settingsEl = el(
    "div",
    "ad-settings",
    el("h3", undefined, "Fournisseur LLM"),
    providerSelect,
    el("label", undefined, "Modèle"),
    modelInput,
    el("label", undefined, "Base URL (OpenAI-compatible)"),
    baseUrlInput,
    el("label", undefined, "Clé API"),
    keyInput,
    warningEl,
    consentLabel,
    el("div", "ad-key-row", keyMaskedEl, forgetKeyBtn),
    el("div", "ad-settings-row", saveSettingsBtn, settingsStatus),
  );

  // -- saisie --
  const inputEl = el("textarea", "ad-input");
  inputEl.setAttribute("rows", "2");
  inputEl.setAttribute("placeholder", "Demandez à l'assistant… (ex. : crée un fichier notes.md avec un plan de projet)");
  inputEl.setAttribute("aria-label", "Message à envoyer à l'assistant");
  const sendBtn = el("button", "ad-send", "Envoyer");
  sendBtn.setAttribute("type", "button");
  const cancelBtn = el("button", "ad-cancel", "Annuler");
  cancelBtn.setAttribute("type", "button");
  const inputBar = el("div", "ad-input-bar", inputEl, sendBtn, cancelBtn);

  drawer.appendChild(header);
  drawer.appendChild(confirmBanner);
  drawer.appendChild(threadEl);
  drawer.appendChild(auditEl);
  drawer.appendChild(settingsEl);
  drawer.appendChild(inputBar);
  root.appendChild(drawer);

  // ---- rendu ----
  function renderThread(): void {
    const snap = controller.snapshot();
    clear(threadEl);
    if (snap.thread.length === 0) {
      threadEl.appendChild(
        el("p", "ad-empty", "Aucun message. Mode mock : « crée un fichier notes.md avec un plan de projet »."),
      );
      return;
    }
    for (const item of snap.thread) {
      if (item.kind === "user") {
        threadEl.appendChild(
          el("div", "ad-msg ad-user", el("span", "ad-role", "Vous"), el("div", "ad-text", item.text)),
        );
      } else if (item.kind === "assistant") {
        const textEl = el("div", "ad-text", item.text);
        const msg = el("div", "ad-msg ad-assistant", el("span", "ad-role", "Assistant"), textEl);
        if (item.streaming) {
          const dot = el("span", "ad-streaming", "●");
          dot.setAttribute("aria-label", "streaming");
          msg.appendChild(dot);
        }
        threadEl.appendChild(msg);
      } else if (item.kind === "notice") {
        threadEl.appendChild(el("div", `ad-notice ad-notice-${item.level}`, item.text));
      } else if (item.kind === "tool") {
        const details = el("details", "ad-tool");
        if (item.open) details.setAttribute("open", "");
        const summary = el(
          "summary",
          "ad-tool-summary",
          el("span", "ad-tool-name", item.tool),
          el("span", "ad-tool-status", ` ${toolStatusLabel(item.status)}`),
          el("span", "ad-tool-id", ` #${item.callId}`),
        );
        details.appendChild(summary);
        details.appendChild(el("div", "ad-tool-label", "Appel"));
        const argsPre = el("pre", "ad-tool-args", jsonPretty(item.args));
        details.appendChild(argsPre);
        if (item.effect) {
          details.appendChild(el("div", "ad-tool-effect", `effet : ${item.effect}`));
        }
        if (item.result) {
          details.appendChild(el("div", "ad-tool-label", "Résultat"));
          const resPre = el("pre", "ad-tool-result", jsonPretty(item.result));
          details.appendChild(resPre);
        }
        // Repli/dépli piloté par le contrôleur (état persistant entre rendus).
        details.addEventListener("toggle", () => {
          const isOpen = details.hasAttribute("open");
          const cur = controller.snapshot().thread.find((t) => t.kind === "tool" && t.id === item.id);
          if (cur && cur.kind === "tool" && cur.open !== isOpen) {
            controller.toggleTool(item.id);
          }
        });
        threadEl.appendChild(details);
      }
    }
  }

  function renderAudit(): void {
    const snap = controller.snapshot();
    clear(auditEl);
    if (snap.audit.length === 0) {
      auditEl.appendChild(el("p", "ad-empty", "Aucune action pour l'instant."));
      return;
    }
    for (const entry of snap.audit) {
      const row = el("div", `ad-audit-row ad-decision-${entry.decision}`);
      row.appendChild(
        el(
          "div",
          "ad-audit-head",
          el("span", "ad-audit-seq", `#${entry.seq}`),
          el("span", "ad-audit-tool", entry.tool),
          el("span", "ad-audit-decision", entry.decision),
          el("span", "ad-audit-ok", entry.ok ? "ok" : `échec${entry.error ? ` (${entry.error})` : ""}`),
        ),
      );
      row.appendChild(
        el(
          "div",
          "ad-audit-detail",
          `effet ${entry.effect} · ${entry.duration_ms} ms · ${entry.args_digest.slice(0, 19)}…`,
        ),
      );
      row.appendChild(el("pre", "ad-audit-summary", jsonPretty(entry.summary)));
      auditEl.appendChild(row);
    }
  }

  function renderStatus(): void {
    const snap = controller.snapshot();
    const label = stateLabel(snap.runState, snap.cancelRequested);
    stateEl.textContent = label;
    stateEl.setAttribute("data-state", snap.runState);
    drawer.setAttribute("data-state", snap.runState);
    drawer.setAttribute("data-streaming", snap.streaming ? "true" : "false");
    drawer.setAttribute("data-view", view);
    if (snap.streaming) {
      streamDot.setAttribute("data-active", "true");
    } else {
      streamDot.removeAttribute("data-active");
    }
    const busy = snap.runState !== "idle" || snap.streaming;
    if (busy) {
      sendBtn.setAttribute("disabled", "");
      cancelBtn.removeAttribute("disabled");
    } else {
      sendBtn.removeAttribute("disabled");
      cancelBtn.setAttribute("disabled", "");
    }
    if (snap.awaitingConfirm) {
      const p = snap.awaitingConfirm;
      confirmBanner.textContent = `Confirmation en attente : ${p.tool} (${p.effect}) — le dialogue de confirmation est rendu par le shell.`;
      confirmBanner.setAttribute("data-active", "true");
    } else {
      confirmBanner.textContent = "";
      confirmBanner.removeAttribute("data-active");
    }
    // onglets / vues
    tabChat.className = view === "chat" ? "ad-tab ad-tab-chat ad-tab-active" : "ad-tab ad-tab-chat";
    tabAudit.className = view === "audit" ? "ad-tab ad-tab-audit ad-tab-active" : "ad-tab ad-tab-audit";
    tabSettings.className =
      view === "settings" ? "ad-tab ad-tab-settings ad-tab-active" : "ad-tab ad-tab-settings";
    threadEl.style.display = view === "chat" ? "" : "none";
    auditEl.style.display = view === "audit" ? "" : "none";
    settingsEl.style.display = view === "settings" ? "" : "none";
    // clé masquée
    keyMaskedEl.textContent = snap.hasStoredKey
      ? `clé enregistrée : ${snap.maskedKey}`
      : snap.maskedKey
        ? `clé en mémoire : ${snap.maskedKey}`
        : "aucune clé enregistrée";
    if (snap.hasStoredKey) {
      forgetKeyBtn.removeAttribute("disabled");
    } else {
      forgetKeyBtn.setAttribute("disabled", "");
    }
    // pré-remplissage initial des champs (sans écraser une saisie en cours)
    if (!settingsInitialized) {
      providerSelect.value = snap.provider;
      modelInput.value = snap.provider === "openai_compat" ? snap.model : "";
      baseUrlInput.value = snap.baseUrl;
      settingsInitialized = true;
    }
  }
  let settingsInitialized = false;

  function render(): void {
    const snap = controller.snapshot();
    renderStatus();
    renderThread();
    if (view === "audit") {
      if (!auditLoaded) {
        auditLoaded = true;
        controller.loadAudit();
      }
      renderAudit();
    }
    // crochet shell (démo) pour la demande de confirmation
    if (options.onConfirmRequested) {
      if (snap.awaitingConfirm && snap.awaitingConfirm.callId !== lastConfirmCallId) {
        lastConfirmCallId = snap.awaitingConfirm.callId;
        const pending = { ...snap.awaitingConfirm };
        options.onConfirmRequested(pending, (approved: boolean) => {
          try {
            bridge.confirm(pending.callId, approved);
          } catch (err) {
            controller.handleEvent("agent.error", {
              session: snap.session,
              code: "CONFIRM_FAILED",
              message: (err as Error).message ?? String(err),
            });
          }
        });
      } else if (!snap.awaitingConfirm) {
        lastConfirmCallId = null;
      }
    }
  }

  // ---- événements UI ----
  function doSend(): void {
    const text = String(inputEl.value ?? "");
    const res = controller.send(text);
    if (res.sent) {
      inputEl.value = "";
    } else if (res.reason === "busy") {
      controller.handleEvent("agent.error", {
        session: controller.snapshot().session,
        code: "BUSY",
        message: "un tour est déjà en cours",
      });
    }
  }

  sendBtn.addEventListener("click", doSend);
  inputEl.addEventListener("keydown", (ev: any) => {
    if (ev.key === "Enter" && !ev.shiftKey) {
      ev.preventDefault?.();
      doSend();
    }
  });
  cancelBtn.addEventListener("click", () => controller.cancel());
  tabChat.addEventListener("click", () => {
    view = "chat";
    render();
  });
  tabAudit.addEventListener("click", () => {
    view = "audit";
    render();
  });
  tabSettings.addEventListener("click", () => {
    view = "settings";
    render();
  });
  providerSelect.addEventListener("change", () => {
    const p = providerSelect.value as ProviderId;
    if (p === "mock") {
      modelInput.value = "";
    } else if (!modelInput.value) {
      modelInput.value = "gpt-4o-mini";
    }
  });
  saveSettingsBtn.addEventListener("click", () => {
    const provider = providerSelect.value as ProviderId;
    const key = String(keyInput.value ?? "").trim();
    const consent = !!consentCheckbox.checked;
    const remember = provider === "openai_compat" && key.length > 0;
    const res = controller.configure({
      provider,
      model: String(modelInput.value ?? ""),
      baseUrl: String(baseUrlInput.value ?? ""),
      apiKey: provider === "openai_compat" && key.length > 0 ? key : undefined,
      rememberKey: remember,
      consent,
    });
    if (res.ok) {
      keyInput.value = "";
      settingsStatus.textContent = remember ? "réglages enregistrés (clé stockée localement)" : "réglages appliqués";
    } else {
      settingsStatus.textContent = `erreur : ${res.error ?? "inconnue"}`;
    }
  });
  forgetKeyBtn.addEventListener("click", () => {
    controller.forgetKey();
    consentCheckbox.checked = false;
    settingsStatus.textContent = "clé oubliée";
  });

  const unsub = controller.onChange(() => render());
  render();

  return {
    element: drawer,
    controller,
    refresh: render,
    unmount() {
      unsub();
      controller.dispose();
      if (drawer.parentNode === root) root.removeChild(drawer);
    },
  };
}

export type { AgentEventTopicName };
