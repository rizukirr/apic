use assert_cmd::Command;
use std::fs;

/// `apic convert` imports a v2.1 collection, mirroring folders into files that
/// then pass `apic validate`.
#[test]
fn convert_imports_v2_1_collection() {
    let work = std::env::temp_dir().join("apic_it_convert");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).unwrap();

    Command::cargo_bin("apic")
        .unwrap()
        .current_dir(&work)
        .args(["init"])
        .assert()
        .success();

    // Drop the template so `validate` below checks only schema validity of the
    // imported contracts: with no template file, conformance enforces nothing
    // (template conformance is covered by template.rs unit tests).
    fs::remove_file(work.join(".apic/template/convention.json")).unwrap();

    let fixture = format!(
        "{}/tests/fixtures/convert/petstore-v2.1.0.json",
        env!("CARGO_MANIFEST_DIR")
    );

    Command::cargo_bin("apic")
        .unwrap()
        .current_dir(&work)
        .args([
            "convert",
            "--postman",
            &fixture,
            "--destination",
            "imported",
        ])
        .assert()
        .success();

    // Files mirror the collection's folder nesting.
    assert!(work.join("imported/pets/list_pets.json").is_file());
    assert!(work.join("imported/pets/get_pet.json").is_file());

    Command::cargo_bin("apic")
        .unwrap()
        .current_dir(&work)
        .args(["validate"])
        .assert()
        .success();

    fs::remove_dir_all(&work).unwrap();
}

/// With `--destination` omitted, `apic convert` writes into the working
/// directory itself (from `.apic/config.toml`).
#[test]
fn convert_without_destination_uses_working_dir() {
    let work = std::env::temp_dir().join("apic_it_convert_default_dest");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).unwrap();

    Command::cargo_bin("apic")
        .unwrap()
        .current_dir(&work)
        .args(["init"])
        .assert()
        .success();

    let fixture = format!(
        "{}/tests/fixtures/convert/petstore-v2.1.0.json",
        env!("CARGO_MANIFEST_DIR")
    );

    // No --destination: files land under the working directory root.
    Command::cargo_bin("apic")
        .unwrap()
        .current_dir(&work)
        .args(["convert", "--postman", &fixture])
        .assert()
        .success();

    assert!(work.join("pets/list_pets.json").is_file());
    assert!(work.join("pets/get_pet.json").is_file());

    fs::remove_dir_all(&work).unwrap();
}

/// `apic convert --openapi` imports a YAML OpenAPI 3.0 spec into one folder per
/// tag, and the generated contracts pass `apic validate`.
#[test]
fn convert_imports_openapi_yaml_spec() {
    let work = std::env::temp_dir().join("apic_it_convert_openapi");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).unwrap();

    Command::cargo_bin("apic")
        .unwrap()
        .current_dir(&work)
        .args(["init"])
        .assert()
        .success();
    fs::remove_file(work.join(".apic/template/convention.json")).unwrap();

    let fixture = format!(
        "{}/tests/fixtures/convert/petstore-openapi-3.0.yaml",
        env!("CARGO_MANIFEST_DIR")
    );

    Command::cargo_bin("apic")
        .unwrap()
        .current_dir(&work)
        .args([
            "convert",
            "--openapi",
            &fixture,
            "--destination",
            "imported",
        ])
        .assert()
        .success();

    let get: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(work.join("imported/pets/get_pet.json")).unwrap())
            .unwrap();
    assert_eq!(get["url"], "https://petstore.example.com/v1/pets/{petId}");
    assert_eq!(get["responses"][0]["schema"]["name"], "Rex");
    assert!(work.join("imported/pets/list_pets.json").is_file());
    assert!(work.join("imported/pets/create_pet.json").is_file());

    Command::cargo_bin("apic")
        .unwrap()
        .current_dir(&work)
        .args(["validate"])
        .assert()
        .success();

    fs::remove_dir_all(&work).unwrap();
}

/// `apic convert` needs exactly one source: neither or both is a usage error.
#[test]
fn convert_requires_exactly_one_source() {
    Command::cargo_bin("apic")
        .unwrap()
        .args(["convert"])
        .assert()
        .failure();
    Command::cargo_bin("apic")
        .unwrap()
        .args(["convert", "--postman", "a.json", "--openapi", "b.yaml"])
        .assert()
        .failure();
}

/// `apic convert --bruno` imports both Bruno formats and their environments.
#[test]
fn convert_imports_bruno_collections() {
    for fmt in ["bru", "yml"] {
        let work = std::env::temp_dir().join(format!("apic_it_convert_bruno_{fmt}"));
        let _ = fs::remove_dir_all(&work);
        fs::create_dir_all(&work).unwrap();

        Command::cargo_bin("apic")
            .unwrap()
            .current_dir(&work)
            .args(["init"])
            .assert()
            .success();
        // Validate checks schema only, as in the Postman test above.
        fs::remove_file(work.join(".apic/template/convention.json")).unwrap();

        let fixture = format!("{}/tests/fixtures/bruno/{fmt}", env!("CARGO_MANIFEST_DIR"));
        let out = Command::cargo_bin("apic")
            .unwrap()
            .current_dir(&work)
            .args(["convert", "--bruno", &fixture, "--json"])
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert!(v["environments"].as_u64().unwrap() >= 1, "{fmt}: {v}");

        Command::cargo_bin("apic")
            .unwrap()
            .current_dir(&work)
            .args(["validate"])
            .assert()
            .success();

        fs::remove_dir_all(&work).unwrap();
    }
}
