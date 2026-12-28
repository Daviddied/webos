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
import { type CredentialStore } from "./keys.js";
import { AssistantController } from "./controller.js";
import type { AgentEventTopicName, AssistantAppContext, ProviderId } from "./types.js";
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
    onConfirmRequested?: (pending: {
        callId: number;
        tool: string;
        args: unknown;
        effect: string;
    }, approve: (approved: boolean) => void) => void;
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
export declare function createAssistantDrawer(root: HTMLElement, ctx: AssistantAppContext, options?: DrawerOptions): DrawerHandle;
export type { AgentEventTopicName };
