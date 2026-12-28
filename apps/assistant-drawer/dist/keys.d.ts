/**
 * Stockage de la clé API (`localStorage`, clé `webos.llm_key.<provider>`, §5.10.3 / §8.5).
 *
 * Règles §8.5 :
 *  - jamais dans le VFS, le snapshot, les logs, les événements ;
 *  - stockée UNIQUEMENT après consentement explicite de l'écran d'avertissement ;
 *  - effacée par « Oublier la clé ».
 *
 * En production, le shell possède le stockage (une app ne stocke rien en
 * localStorage, §5.10.1). Le drawer accepte donc un `CredentialStore` injecté ;
 * `createLocalStorageKeyStore` est l'implémentation de référence pour la démo
 * et les tests.
 */
/** Clé localStorage d'une clé API (nom contractuel §5.10.3). */
export declare const apiKeyStorageName: (provider: string) => string;
/** Clé localStorage du consentement d'avertissement. */
export declare const apiKeyConsentName: (provider: string) => string;
/** Texte d'avertissement obligatoire (§8.5.2). */
export declare const API_KEY_WARNING = "La cl\u00E9 est lisible par tout script ex\u00E9cut\u00E9 sur cette origine ; utilisez une cl\u00E9 d\u00E9di\u00E9e avec quota.";
export interface CredentialStore {
    load(provider: string): string | null;
    /** Enregistre la clé seulement si `consent === true` (sinon lève une erreur). */
    save(provider: string, key: string, consent: boolean): void;
    clear(provider: string): void;
    hasConsent(provider: string): boolean;
}
interface StorageLike {
    getItem(key: string): string | null;
    setItem(key: string, value: string): void;
    removeItem(key: string): void;
}
/** Store `localStorage` avec consentement explicite. */
export declare function createLocalStorageKeyStore(storage: StorageLike): CredentialStore;
/** Masque une clé pour l'affichage (`sk-…abcd` → jamais la valeur complète). */
export declare function maskKey(key: string | null): string;
export {};
