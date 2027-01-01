fn main() {
    // Commandes du logiciel que ses pages peuvent appeler. Sans cette liste,
    // Tauri refuse toute commande venant du site (adresse distante) :
    // « Command … not allowed by ACL ». Chaque page n'a ensuite droit qu'à
    // celles que lui donnent ses autorisations (dossier capabilities).
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "mini_report",
            "media_tracks",
            "window_action",
            "open_external",
            "menage_scan",
            "menage_rename",
            "menage_trash",
            "trash_video",
            "downloads_scan",
            "downloads_move",
            "renames_synced",
            "library_status",
            "library_search",
            "library_use",
            "library_choose",
            "sound",
            "film_state",
            "film_do",
        ]),
    ))
    .expect("préparation de Tauri impossible");
}
