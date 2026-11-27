fn main() {
    let mut attributes = tauri_build::Attributes::new();

    // Droits administrateur seulement pour la version finale (`npm run tauri build`).
    // En développement (`npm run tauri dev`), un exe qui exige l'admin refuserait
    // de démarrer depuis un terminal normal : on garde donc le manifeste par défaut.
    // `PROFILE` est fourni par Cargo au script de compilation : "debug" ou "release".
    //
    // Le manifeste (admin.manifest) :
    // - requireAdministrator : Windows affiche la demande d'autorisation (UAC) au lancement ;
    // - Common-Controls 6.0 : repris du manifeste par défaut de Tauri, sans lui les
    //   boîtes de dialogue natives de Windows s'affichent mal.
    //
    // ATTENTION : ce fichier doit rester en ASCII pur, sans ligne `<?xml ...?>` ni
    // commentaire. Il est recopié ligne par ligne dans le fichier de ressources de
    // Windows, chaque ligne précédée d'un espace : une déclaration `<?xml` qui n'est
    // plus au tout début, ou un accent mal converti, rend le manifeste invalide et
    // l'exe refuse de démarrer (« configuration côte-à-côte incorrecte »).
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        attributes = attributes.windows_attributes(
            tauri_build::WindowsAttributes::new().app_manifest(include_str!("admin.manifest")),
        );
    }
    println!("cargo:rerun-if-changed=admin.manifest");

    tauri_build::try_build(attributes).expect("échec du script de compilation Tauri");
}
