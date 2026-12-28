/**
 * App Assistant — panneau agentique réel (§5.8–5.10.1).
 *
 * Branche le composant `@webos/assistant-drawer` (t_0418cf73) sur le noyau
 * WASM : `ctx.agent` (syscalls 0x50–0x55 + bus `agent.>`) est injecté comme
 * `AgentBridge`. Le dialogue de confirmation F-16 reste rendu par le shell
 * (`chrome/confirm-dialog.ts`) : le drawer n'appelle jamais `agent.confirm`.
 * Mode par défaut : provider `mock` (déterministe, zéro réseau, sans clé API).
 */
import { createAssistantDrawer } from '../../../assistant-drawer/src/index.js';
import '../../../assistant-drawer/styles.css';
import type { AppContext, AppDefinition } from '../bridge/contract';
import type {
  AgentConfig as DrawerAgentConfig,
  AgentState as DrawerAgentState,
  AuditEntry as DrawerAuditEntry,
} from '../../../assistant-drawer/src/types.js';

export const assistantApp: AppDefinition = {
  id: 'assistant',
  title: 'Assistant',
  icon: 'assistant',
  singleton: true,
  presentation: 'drawer',
  defaultSize: { w: 380, h: 600 },
  minSize: { w: 320, h: 400 },
  mount(root: HTMLElement, ctx: AppContext): () => void {
    root.classList.add('app', 'app--assistant');

    // Adaptateur AppContext (§5.10.1) → AgentBridge attendu par le drawer.
    const bridge = {
      configure(cfg: DrawerAgentConfig) {
        return ctx.agent.configure(cfg as unknown as Parameters<typeof ctx.agent.configure>[0]);
      },
      send(session: string, text: string) {
        ctx.agent.send(session, text);
      },
      cancel(session: string) {
        ctx.agent.cancel(session);
      },
      confirm(callId: number, approved: boolean) {
        // Jamais utilisé par le drawer en production ; le shell appelle 0x53.
        ctx.agent.confirm(callId, approved);
      },
      state(session: string) {
        return ctx.agent.state(session) as unknown as DrawerAgentState;
      },
      on(topic: string, cb: (payload: unknown) => void) {
        return ctx.agent.on(topic as Parameters<typeof ctx.agent.on>[0], cb);
      },
      getAudit() {
        return (ctx.agent.audit?.() ?? []) as unknown as DrawerAuditEntry[];
      },
    };

    const handle = createAssistantDrawer(
      root,
      { agent: bridge, appId: 'assistant' } as never,
      {
        onClose: () => {
          document.dispatchEvent(new CustomEvent('webos:drawer-close', { detail: { appId: 'assistant' } }));
        },
      },
    );

    // Configure la session `main` en mode mock dès l'ouverture : la démo
    // fonctionne sans clé API ni réseau (critère §6.6.5).
    handle.controller.configure({ provider: 'mock' });

    return () => {
      handle.unmount();
      root.classList.remove('app', 'app--assistant');
    };
  },
};
