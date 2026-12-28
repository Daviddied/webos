//! VFS in-memory (§5.7) : arborescence fichiers/dossiers, normalisation de
//! chemins (§5.7.1), quotas (§5.7.4), chemins protégés, sérialisation pour
//! snapshot. Le noyau ne fait **aucune** E/S plateforme : la persistance passe
//! par les hostcalls `storage.*` (§5.3, module `persist`).

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use sys_api::{Capability, DirEntry, Errno, NodeKind, Stat, SysError, SysResult};

/// Mode POSIX simplifié d'un fichier.
pub const MODE_FILE: u16 = 0o644;
/// Mode POSIX simplifié d'un dossier.
pub const MODE_DIR: u16 = 0o755;

/// Contexte d'appel : capacités + origine. Les règles de chemins protégés
/// (§5.7.2) sont appliquées ici pour **tous** les appelants (syscall, CLI,
/// outils d'agent) — règle unique, pas de duplication.
#[derive(Debug, Clone)]
pub struct Ctx {
    /// L'appelant est-il l'hôte (toutes capacités, écriture `/system`) ?
    pub is_host: bool,
    /// Capacités de l'appelant.
    pub caps: Vec<Capability>,
}

impl Ctx {
    /// Contexte hôte (toutes capacités).
    #[must_use]
    pub fn host() -> Self {
        Self {
            is_host: true,
            caps: vec![],
        }
    }

    /// Capability requise, sinon `EACCES`.
    pub fn require(&self, cap: Capability) -> SysResult<()> {
        if self.is_host || self.caps.contains(&cap) {
            Ok(())
        } else {
            Err(SysError::new(
                Errno::Eacces,
                format!("capacité requise: {}", cap_name(cap)),
            ))
        }
    }
}

fn cap_name(c: Capability) -> &'static str {
    match c {
        Capability::FsRead => "fs.read",
        Capability::FsWrite => "fs.write",
        Capability::FsAdmin => "fs.admin",
        Capability::TermExec => "term.exec",
        Capability::UiControl => "ui.control",
        Capability::NetLlm => "net.llm",
        Capability::AgentControl => "agent.control",
    }
}

/// Un nœud fichier.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileNode {
    /// Contenu.
    pub data: Vec<u8>,
    /// Mode (0o644).
    pub mode: u16,
    /// Création (ms epoch).
    pub created_ms: u64,
    /// Dernière mutation (ms epoch).
    pub modified_ms: u64,
    /// Génération de la dernière mutation.
    pub generation: u64,
}

/// Un nœud dossier.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirNode {
    /// Noms des enfants (triés).
    pub children: BTreeSet<String>,
    /// Mode (0o755).
    pub mode: u16,
    /// Création (ms epoch).
    pub created_ms: u64,
    /// Dernière mutation (ms epoch).
    pub modified_ms: u64,
    /// Génération de la dernière mutation.
    pub generation: u64,
}

/// Le système de fichiers.
#[derive(Debug, Clone, Default)]
pub struct Vfs {
    /// Fichiers par chemin absolu normalisé.
    pub files: HashMap<String, FileNode>,
    /// Dossiers par chemin absolu normalisé (toujours `/` inclus).
    pub dirs: HashMap<String, DirNode>,
    /// Compteur global de mutations (incrémenté à chaque mutation).
    pub generation: u64,
    /// Octets totaux de fichiers.
    pub total_bytes: u64,
}

/// Normalise un chemin absolu (§5.7.1).
///
/// - doit commencer par `/` (sinon `EINVAL`) ;
/// - résout `.` et `..` par pile ; `..` au-delà de la racine → `EINVAL`
///   (CT-10 : jamais de traversée de racine) ;
/// - composant > 64 octets ou chemin > 256 octets → `ENAMETOOLONG` ;
/// - profondeur > 16 → `EINVAL`.
pub fn normalize(path: &str) -> SysResult<String> {
    if !path.starts_with('/') {
        return Err(SysError::new(
            Errno::Einval,
            "chemin relatif (absolu attendu)",
        ));
    }
    if path.len() > 256 {
        return Err(SysError::new(Errno::Enametoolong, "chemin > 256 octets"));
    }
    let mut stack: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp.len() > 64 {
            return Err(SysError::new(Errno::Enametoolong, "composant > 64 octets"));
        }
        if comp == ".." {
            if stack.is_empty() {
                return Err(SysError::new(
                    Errno::Einval,
                    "traversée de la racine interdite",
                ));
            }
            stack.pop();
        } else {
            stack.push(comp);
        }
    }
    if stack.len() > 16 {
        return Err(SysError::new(Errno::Einval, "profondeur > 16"));
    }
    if stack.is_empty() {
        return Ok("/".to_string());
    }
    Ok(format!("/{}", stack.join("/")))
}

/// Résout un chemin normalisé existant en (kind, chemin).
fn resolve(vfs: &Vfs, path: &str) -> SysResult<(NodeKind, String)> {
    if path == "/" {
        return Ok((NodeKind::Dir, "/".to_string()));
    }
    let comps: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let mut cur = String::new();
    for (i, c) in comps.iter().enumerate() {
        let is_last = i == comps.len() - 1;
        cur.push('/');
        cur.push_str(c);
        if vfs.dirs.contains_key(&cur) {
            if is_last {
                return Ok((NodeKind::Dir, cur));
            }
        } else if vfs.files.contains_key(&cur) {
            if is_last {
                return Ok((NodeKind::File, cur));
            }
            return Err(SysError::new(
                Errno::Enotdir,
                "composant intermédiaire est un fichier",
            ));
        } else {
            return Err(SysError::new(
                Errno::Enoent,
                format!("chemin inconnu: {cur}"),
            ));
        }
    }
    Err(SysError::new(Errno::Enoent, "chemin inconnu"))
}

/// Le chemin est-il sous `prefix` (limite de composant respectée) ?
fn under(path: &str, prefix: &str) -> bool {
    path == prefix || path.starts_with(&format!("{prefix}/"))
}

/// `/var/log/agent` est protégé (§5.7.2) : écriture `EACCES`, suppression
/// `EPERM` même pour l'hôte.
fn is_protected_log(path: &str) -> bool {
    under(path, "/var/log/agent")
}

impl Vfs {
    /// Crée un Vfs vide avec la racine.
    #[must_use]
    pub fn new() -> Self {
        let mut vfs = Self::default();
        vfs.dirs.insert(
            "/".to_string(),
            DirNode {
                children: BTreeSet::new(),
                mode: MODE_DIR,
                created_ms: 0,
                modified_ms: 0,
                generation: 0,
            },
        );
        vfs
    }

    /// Arborescence standard créée par `init` au premier boot (§5.7.2).
    /// N'incrémente **pas** `generation` et n'émet aucun `fs.changed`
    /// (constat revue contradictoire : `init` hors comptage).
    pub fn ensure_tree(&mut self, now_ms: u64) {
        for dir in [
            "/",
            "/home",
            "/home/user",
            "/system",
            "/var",
            "/var/log",
            "/var/log/agent",
            "/tmp",
        ] {
            if !self.dirs.contains_key(dir) {
                self.dirs.insert(
                    dir.to_string(),
                    DirNode {
                        children: BTreeSet::new(),
                        mode: MODE_DIR,
                        created_ms: now_ms,
                        modified_ms: now_ms,
                        generation: 0,
                    },
                );
                if let Some(parent) = parent_dir(dir) {
                    if let Some(d) = self.dirs.get_mut(&parent) {
                        d.children
                            .insert(dir.rsplit('/').next().unwrap_or("").to_string());
                    }
                }
            }
        }
        // README pré-écrit + audit.jsonl vide (sans génération).
        if !self.files.contains_key("/home/user/README.md") {
            self.files.insert(
                "/home/user/README.md".to_string(),
                FileNode {
                    data: b"# webos\n\nBienvenue. Tapez `help` dans le terminal pour la liste des commandes.\n".to_vec(),
                    mode: MODE_FILE,
                    created_ms: now_ms,
                    modified_ms: now_ms,
                    generation: 0,
                },
            );
            self.total_bytes += 96;
            if let Some(d) = self.dirs.get_mut("/home/user") {
                d.children.insert("README.md".to_string());
            }
        }
        if !self.files.contains_key("/var/log/agent/audit.jsonl") {
            self.files.insert(
                "/var/log/agent/audit.jsonl".to_string(),
                FileNode {
                    data: vec![],
                    mode: MODE_FILE,
                    created_ms: now_ms,
                    modified_ms: now_ms,
                    generation: 0,
                },
            );
            if let Some(d) = self.dirs.get_mut("/var/log/agent") {
                d.children.insert("audit.jsonl".to_string());
            }
        }
    }

    /// Vide `/tmp` au boot (§5.7.2) — après restauration.
    pub fn clear_tmp(&mut self) {
        let tmp_files: Vec<String> = self
            .files
            .keys()
            .filter(|p| under(p, "/tmp"))
            .cloned()
            .collect();
        for p in tmp_files {
            if let Some(f) = self.files.remove(&p) {
                self.total_bytes = self.total_bytes.saturating_sub(f.data.len() as u64);
            }
            if let Some(name) = p.rsplit('/').next() {
                if let Some(d) = self.dirs.get_mut("/tmp") {
                    d.children.remove(name);
                }
            }
        }
    }

    /// Stat d'un chemin existant.
    pub fn stat(&self, path: &str) -> SysResult<Stat> {
        let (kind, resolved) = resolve(self, path)?;
        match kind {
            NodeKind::Dir => {
                let d = &self.dirs[&resolved];
                Ok(Stat {
                    path: resolved,
                    kind,
                    size: 0,
                    created_ms: d.created_ms,
                    modified_ms: d.modified_ms,
                    generation: d.generation,
                    mode: d.mode,
                })
            }
            NodeKind::File => {
                let f = &self.files[&resolved];
                Ok(Stat {
                    path: resolved,
                    kind,
                    size: f.data.len() as u64,
                    created_ms: f.created_ms,
                    modified_ms: f.modified_ms,
                    generation: f.generation,
                    mode: f.mode,
                })
            }
        }
    }

    /// Lit `max` octets à `offset` (si `max` > 65536 → `EINVAL`).
    pub fn read(&self, path: &str, offset: u64, max: u64) -> SysResult<(Vec<u8>, bool)> {
        if max > 65536 {
            return Err(SysError::new(Errno::Einval, "max > 65536"));
        }
        let (kind, resolved) = resolve(self, path)?;
        if kind == NodeKind::Dir {
            return Err(SysError::new(Errno::Eisdir, "lecture d'un dossier"));
        }
        let f = &self.files[&resolved];
        let start = usize::min(offset as usize, f.data.len());
        let end = usize::min(start + max as usize, f.data.len());
        let data = f.data[start..end].to_vec();
        let eof = (offset as usize) + data.len() >= f.data.len();
        Ok((data, eof))
    }

    /// Écrit (append) `data` à la fin du fichier. Quotas atomiques (§5.7.4) :
    /// si l'un des deux est dépassé, rien n'est écrit (`EQUOTA`, CT-13).
    /// Incrémente `generation` + `modified_ms`.
    pub fn write(
        &mut self,
        path: &str,
        data: &[u8],
        max_file: u64,
        max_vfs: u64,
        now_ms: u64,
    ) -> SysResult<u64> {
        let (kind, resolved) = resolve(self, path)?;
        if is_protected_log(&resolved) {
            return Err(SysError::new(
                Errno::Eacces,
                "/var/log/agent protégé en écriture",
            ));
        }
        if kind == NodeKind::Dir {
            return Err(SysError::new(Errno::Eisdir, "écriture sur un dossier"));
        }
        let f = self.files.get_mut(&resolved).expect("résolu ci-dessus");
        let new_len = f.data.len() as u64 + data.len() as u64;
        if new_len > max_file {
            return Err(SysError::new(
                Errno::Equota,
                "taille fichier maximale dépassée",
            ));
        }
        if self.total_bytes + data.len() as u64 > max_vfs {
            return Err(SysError::new(Errno::Equota, "quota VFS dépassé"));
        }
        f.data.extend_from_slice(data);
        self.total_bytes += data.len() as u64;
        self.generation += 1;
        f.generation = self.generation;
        f.modified_ms = now_ms;
        Ok(data.len() as u64)
    }

    /// Tronque un fichier à 0 (mutation, `generation` ++).
    pub fn truncate(&mut self, path: &str, now_ms: u64) -> SysResult<()> {
        let (kind, resolved) = resolve(self, path)?;
        if is_protected_log(&resolved) {
            return Err(SysError::new(
                Errno::Eacces,
                "/var/log/agent protégé en écriture",
            ));
        }
        if kind == NodeKind::Dir {
            return Err(SysError::new(Errno::Eisdir, "troncature d'un dossier"));
        }
        let f = self.files.get_mut(&resolved).expect("résolu");
        self.total_bytes = self.total_bytes.saturating_sub(f.data.len() as u64);
        f.data.clear();
        self.generation += 1;
        f.generation = self.generation;
        f.modified_ms = now_ms;
        Ok(())
    }

    /// Crée un fichier vide (ou rafraîchit le mtime s'il existe). Le parent
    /// doit exister en tant que dossier. `generation` ++ à la création.
    pub fn touch(&mut self, path: &str, now_ms: u64) -> SysResult<()> {
        if is_protected_log(path) {
            return Err(SysError::new(
                Errno::Eacces,
                "/var/log/agent protégé en écriture",
            ));
        }
        if self.dirs.contains_key(path) {
            return Err(SysError::new(Errno::Eisdir, "un dossier porte ce nom"));
        }
        if let Some(f) = self.files.get_mut(path) {
            f.modified_ms = now_ms;
            return Ok(());
        }
        if let Some(parent) = parent_dir(path) {
            if !self.dirs.contains_key(&parent) {
                return Err(SysError::new(Errno::Enoent, "dossier parent inexistant"));
            }
        }
        self.files.insert(
            path.to_string(),
            FileNode {
                data: vec![],
                mode: MODE_FILE,
                created_ms: now_ms,
                modified_ms: now_ms,
                generation: self.generation,
            },
        );
        self.generation += 1;
        if let (Some(parent), Some(name)) = (parent_dir(path), path.rsplit('/').next()) {
            if let Some(d) = self.dirs.get_mut(&parent) {
                d.children.insert(name.to_string());
                d.modified_ms = now_ms;
            }
        }
        Ok(())
    }

    /// Liste un dossier (trié par nom). `truncated` si > 1000 entrées.
    pub fn list(&self, path: &str) -> SysResult<(Vec<DirEntry>, bool)> {
        let (kind, resolved) = resolve(self, path)?;
        if kind == NodeKind::File {
            return Err(SysError::new(Errno::Enotdir, "liste sur un fichier"));
        }
        let d = &self.dirs[&resolved];
        let mut entries = Vec::new();
        let mut truncated = false;
        for name in &d.children {
            let child = if resolved == "/" {
                format!("/{name}")
            } else {
                format!("{resolved}/{name}")
            };
            let (ckind, size) = if let Some(f) = self.files.get(&child) {
                (NodeKind::File, f.data.len() as u64)
            } else if let Some(cd) = self.dirs.get(&child) {
                let _ = cd;
                (NodeKind::Dir, 0)
            } else {
                continue;
            };
            if entries.len() >= 1000 {
                truncated = true;
                break;
            }
            entries.push(DirEntry {
                name: name.clone(),
                path: child,
                kind: ckind,
                size,
            });
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok((entries, truncated))
    }

    /// Crée un dossier. `recursive` crée les parents. Retourne le nombre de
    /// dossiers créés. Incrémente `generation`.
    pub fn mkdir(&mut self, path: &str, recursive: bool, now_ms: u64) -> SysResult<u32> {
        if is_protected_log(path) {
            return Err(SysError::new(
                Errno::Eacces,
                "/var/log/agent protégé en écriture",
            ));
        }
        if self.dirs.contains_key(path) {
            if recursive {
                return Ok(0);
            }
            return Err(SysError::new(Errno::Eexist, "dossier existe déjà"));
        }
        if self.files.contains_key(path) {
            return Err(SysError::new(Errno::Eexist, "un fichier porte ce nom"));
        }
        // parents
        let mut created = 0;
        if recursive {
            let mut cur = String::new();
            for comp in path.trim_start_matches('/').split('/') {
                cur.push('/');
                cur.push_str(comp);
                if !self.dirs.contains_key(&cur) {
                    self.mkdir_single(&cur, now_ms);
                    created += 1;
                }
            }
        } else {
            // le parent doit exister en tant que dossier
            if let Some(parent) = parent_dir(path) {
                if !self.dirs.contains_key(&parent) {
                    return Err(SysError::new(Errno::Enoent, "dossier parent inexistant"));
                }
            }
        }
        self.mkdir_single(path, now_ms);
        created += 1;
        self.generation += 1;
        Ok(created)
    }

    fn mkdir_single(&mut self, path: &str, now_ms: u64) {
        self.dirs.insert(
            path.to_string(),
            DirNode {
                children: BTreeSet::new(),
                mode: MODE_DIR,
                created_ms: now_ms,
                modified_ms: now_ms,
                generation: self.generation,
            },
        );
        if let Some(parent) = parent_dir(path) {
            if let Some(name) = path.rsplit('/').next() {
                if let Some(d) = self.dirs.get_mut(&parent) {
                    d.children.insert(name.to_string());
                    d.modified_ms = now_ms;
                }
            }
        }
    }

    /// Supprime un fichier ou un dossier. `recursive` pour les dossiers non
    /// vides. Retourne le nombre de nœuds supprimés. `EBUSY` si fichier ouvert
    /// (l'appelant vérifie les `Fd`). `/` → `EPERM`. `/var/log/agent` → `EPERM`.
    pub fn rm(&mut self, path: &str, recursive: bool) -> SysResult<u32> {
        if path == "/" {
            return Err(SysError::new(Errno::Eperm, "la racine ne se supprime pas"));
        }
        if is_protected_log(path) {
            return Err(SysError::new(
                Errno::Eperm,
                "/var/log/agent protégé en suppression",
            ));
        }
        let (kind, resolved) = resolve(self, path)?;
        match kind {
            NodeKind::File => {
                let f = self.files.remove(&resolved).expect("résolu");
                self.total_bytes = self.total_bytes.saturating_sub(f.data.len() as u64);
                self.unlink(&resolved);
                self.generation += 1;
                Ok(1)
            }
            NodeKind::Dir => {
                let d = self.dirs.get(&resolved).expect("résolu");
                if !d.children.is_empty() && !recursive {
                    return Err(SysError::new(
                        Errno::Eisdir,
                        "dossier non vide (recursive requis)",
                    ));
                }
                // collect all descendants
                let mut to_remove = vec![resolved.clone()];
                if recursive {
                    let mut stack = vec![resolved.clone()];
                    while let Some(cur) = stack.pop() {
                        if let Some(cd) = self.dirs.get(&cur) {
                            for name in &cd.children {
                                let child = if cur == "/" {
                                    format!("/{name}")
                                } else {
                                    format!("{cur}/{name}")
                                };
                                if self.files.contains_key(&child) {
                                    to_remove.push(child);
                                } else {
                                    stack.push(child.clone());
                                    to_remove.push(child);
                                }
                            }
                        }
                    }
                }
                let mut removed = 0;
                for node in &to_remove {
                    if let Some(f) = self.files.remove(node) {
                        self.total_bytes = self.total_bytes.saturating_sub(f.data.len() as u64);
                        removed += 1;
                    } else if self.dirs.remove(node).is_some() {
                        removed += 1;
                    }
                }
                // unlink the top dir from its parent
                self.unlink(&resolved);
                self.generation += 1;
                Ok(removed)
            }
        }
    }

    fn unlink(&mut self, path: &str) {
        if let Some(parent) = parent_dir(path) {
            if let Some(name) = path.rsplit('/').next() {
                if let Some(d) = self.dirs.get_mut(&parent) {
                    d.children.remove(name);
                }
            }
        }
    }

    /// Renomme un fichier (pas de dossier en v1). `to` existant → `EEXIST`.
    pub fn rename(&mut self, from: &str, to: &str, now_ms: u64) -> SysResult<()> {
        if is_protected_log(from) || is_protected_log(to) {
            return Err(SysError::new(
                Errno::Eacces,
                "/var/log/agent protégé en renommage",
            ));
        }
        let (fkind, fresolved) = resolve(self, from)?;
        if fkind == NodeKind::Dir {
            return Err(SysError::new(
                Errno::Eisdir,
                "renommage de dossier non supporté en v1",
            ));
        }
        if self.dirs.contains_key(to) || self.files.contains_key(to) {
            return Err(SysError::new(Errno::Eexist, "destination existe déjà"));
        }
        // parent de `to` doit être un dossier existant
        if let Some(parent) = parent_dir(to) {
            if !self.dirs.contains_key(&parent) {
                return Err(SysError::new(
                    Errno::Enoent,
                    "dossier parent de la destination inexistant",
                ));
            }
        }
        let mut f = self.files.remove(&fresolved).expect("résolu");
        f.modified_ms = now_ms;
        self.generation += 1;
        f.generation = self.generation;
        self.files.insert(to.to_string(), f);
        self.unlink(&fresolved);
        if let Some(parent) = parent_dir(to) {
            if let Some(name) = to.rsplit('/').next() {
                if let Some(d) = self.dirs.get_mut(&parent) {
                    d.children.insert(name.to_string());
                }
            }
        }
        Ok(())
    }

    /// Le chemin existe-il ?
    #[must_use]
    pub fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.dirs.contains_key(path)
    }

    /// Le chemin est-il un dossier ?
    #[must_use]
    pub fn is_dir(&self, path: &str) -> bool {
        self.dirs.contains_key(path)
    }

    /// Nombre de fichiers.
    #[must_use]
    pub fn file_count(&self) -> u64 {
        self.files.len() as u64
    }
}

/// Dossier parent d'un chemin normalisé (`None` pour `/`).
#[must_use]
pub fn parent_dir(path: &str) -> Option<String> {
    if path == "/" {
        return None;
    }
    match path.rfind('/') {
        Some(0) => Some("/".to_string()),
        Some(i) => Some(path[..i].to_string()),
        None => None,
    }
}

/// Nom final d'un chemin.
#[must_use]
pub fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or("")
}
