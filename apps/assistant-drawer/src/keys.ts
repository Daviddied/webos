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
export const apiKeyStorageName = (provider: string): string => `webos.llm_key.${provider}`;
/** Clé localStorage du consentement d'avertissement. */
export const apiKeyConsentName = (provider: string): string => `webos.llm_key_consent.${provider}`;

/** Texte d'avertissement obligatoire (§8.5.2). */
export const API_KEY_WARNING =
  "La clé est lisible par tout script exécuté sur cette origine ; utilisez une clé dédiée avec quota.";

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
export function createLocalStorageKeyStore(storage: StorageLike): CredentialStore {
  return {
    load(provider: string): string | null {
      const v = storage.getItem(apiKeyStorageName(provider));
      return v && v.length > 0 ? v : null;
    },
    save(provider: string, key: string, consent: boolean): void {
      if (!consent) {
        throw new Error("consentement requis avant de stocker la clé API dans localStorage");
      }
      const trimmed = key.trim();
      if (!trimmed) {
        throw new Error("clé vide");
      }
      storage.setItem(apiKeyStorageName(provider), trimmed);
      storage.setItem(apiKeyConsentName(provider), "1");
    },
    clear(provider: string): void {
      storage.removeItem(apiKeyStorageName(provider));
      storage.removeItem(apiKeyConsentName(provider));
    },
    hasConsent(provider: string): boolean {
      return storage.getItem(apiKeyConsentName(provider)) === "1";
    },
  };
}

/** Masque une clé pour l'affichage (`sk-…abcd` → jamais la valeur complète). */
export function maskKey(key: string | null): string {
  if (!key) return "";
  if (key.length <= 4) return "••••";
  return `••••${key.slice(-4)}`;
}
