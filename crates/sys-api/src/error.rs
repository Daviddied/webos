//! Errno (§5.0.3) — modèle d'erreur unique. Codes numériques **stables,
//! jamais réutilisés**. Table normative ARCHITECTURE.md §5.0.3 (codes 0..=22 ;
//! le code 0 = `OK` succès, les 22 codes d'erreur sont 1..=22).

use serde::{Deserialize, Serialize};

/// Codes d'erreur stables (table §5.0.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Errno {
    /// 0 — succès.
    Ok = 0,
    /// 1 — opération interdite (identifiant protégé, origine non autorisée).
    Eperm = 1,
    /// 2 — identifiant/chemin inconnu.
    Enoent = 2,
    /// 3 — erreur d'E/S (hôte, stockage).
    Eio = 3,
    /// 4 — `Fd` invalide ou fermé.
    Ebadf = 4,
    /// 5 — mémoire/quota de tâches épuisé.
    Enomem = 5,
    /// 6 — argument invalide.
    Einval = 6,
    /// 7 — stockage de l'hôte plein.
    Enospc = 7,
    /// 8 — syscall inconnu pour cette version.
    Enosys = 8,
    /// 9 — ressource occupée (fichier ouvert, tour en cours).
    Ebusy = 9,
    /// 10 — délai expiré.
    Etimedout = 10,
    /// 11 — canal fermé en écriture.
    Epipe = 11,
    /// 12 — capacité manquante.
    Eacces = 12,
    /// 13 — existe déjà.
    Eexist = 13,
    /// 14 — composant intermédiaire n'est pas un dossier.
    Enotdir = 14,
    /// 15 — opération fichier sur un dossier.
    Eisdir = 15,
    /// 16 — chemin > 256 octets ou nom > 64 octets.
    Enametoolong = 16,
    /// 17 — réponse d'hôte ou message malformé.
    Eproto = 17,
    /// 18 — opération annulée (channel fermé).
    Ecanceled = 18,
    /// 19 — quota interne du noyau dépassé (VFS, taille d'outil).
    Equota = 19,
    /// 20 — fonctionnalité non supportée.
    Enotsup = 20,
    /// 21 — taille maximale dépassée.
    E2big = 21,
    /// 22 — non bloquant : ressource temporairement indisponible.
    Eagain = 22,
}

impl Errno {
    /// Valeur numérique stable (jamais réutilisée).
    #[must_use]
    pub fn code(self) -> u32 {
        self as u32
    }

    /// Nom stable (utilisé dans `SysReply.err.name` et le préfixe stderr CLI).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Eperm => "EPERM",
            Self::Enoent => "ENOENT",
            Self::Eio => "EIO",
            Self::Ebadf => "EBADF",
            Self::Enomem => "ENOMEM",
            Self::Einval => "EINVAL",
            Self::Enospc => "ENOSPC",
            Self::Enosys => "ENOSYS",
            Self::Ebusy => "EBUSY",
            Self::Etimedout => "ETIMEDOUT",
            Self::Epipe => "EPIPE",
            Self::Eacces => "EACCES",
            Self::Eexist => "EEXIST",
            Self::Enotdir => "ENOTDIR",
            Self::Eisdir => "EISDIR",
            Self::Enametoolong => "ENAMETOOLONG",
            Self::Eproto => "EPROTO",
            Self::Ecanceled => "ECANCELED",
            Self::Equota => "EQUOTA",
            Self::Enotsup => "ENOTSUP",
            Self::E2big => "E2BIG",
            Self::Eagain => "EAGAIN",
        }
    }

    /// Toutes les entrées, dans l'ordre des codes (test de table §9.1).
    #[must_use]
    pub fn all() -> [Errno; 23] {
        [
            Self::Ok,
            Self::Eperm,
            Self::Enoent,
            Self::Eio,
            Self::Ebadf,
            Self::Enomem,
            Self::Einval,
            Self::Enospc,
            Self::Enosys,
            Self::Ebusy,
            Self::Etimedout,
            Self::Epipe,
            Self::Eacces,
            Self::Eexist,
            Self::Enotdir,
            Self::Eisdir,
            Self::Enametoolong,
            Self::Eproto,
            Self::Ecanceled,
            Self::Equota,
            Self::Enotsup,
            Self::E2big,
            Self::Eagain,
        ]
    }
}

/// Erreur système : code stable + message humain (§5.0.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysError {
    /// Code numérique stable.
    pub code: Errno,
    /// Message humain (désinfecté : jamais de secret).
    pub message: String,
}

impl SysError {
    /// Construit une erreur avec un message formaté.
    pub fn new(code: Errno, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<Errno> for SysError {
    fn from(code: Errno) -> Self {
        Self {
            code,
            message: code.name().to_string(),
        }
    }
}

/// Résultat système canonique.
pub type SysResult<T> = Result<T, SysError>;
