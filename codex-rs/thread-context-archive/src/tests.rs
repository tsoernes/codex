use super::*;

fn record(position: usize, text: &str) -> ArchiveRecord {
    ArchiveRecord {
        handle: Uuid::new_v4().to_string(),
        item_id: format!("message-{position}"),
        role: "user".to_string(),
        position,
        content_index: 0,
        start_byte: 0,
        end_byte: text.len(),
        source_sha256: text_sha256(text),
        text_sha256: text_sha256(text),
        summary: "previous message".to_string(),
        text: text.to_string(),
        estimated_original_tokens: 100,
        estimated_placeholder_tokens: 20,
    }
}

#[test]
fn round_trip_list_order_and_thread_isolation() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let thread_id = Uuid::new_v4().to_string();
    let first = ArchiveStore::new(home.path(), &thread_id)?;
    let other = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let later = record(5, "second");
    let earlier = record(2, "first æøå");
    first.insert(&later)?;
    first.insert(&earlier)?;
    assert_eq!(first.list()?, vec![earlier.clone(), later.clone()]);
    assert_eq!(first.read(&earlier.handle)?, earlier);
    assert!(other.list()?.is_empty());
    assert_eq!(later.saved_tokens(), 80);
    assert_eq!(later.saved_percent(), 80.0);
    assert!(later.placeholder().contains(&later.handle));
    assert!(first.insert(&later).is_err());
    assert_eq!(first.read(&later.handle)?, later);
    Ok(())
}

#[test]
fn reject_invalid_handles_and_records() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    assert!(ArchiveStore::new(home.path(), "../bad").is_err());
    let store = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let mut entry = record(0, "hello");
    entry.role = "developer".to_string();
    assert!(store.insert(&entry).is_err());
    entry.role = "user".to_string();
    entry.end_byte += 1;
    assert!(store.insert(&entry).is_err());
    assert!(store.read("../../other").is_err());
    assert!(store.list()?.is_empty());
    Ok(())
}

#[test]
fn deletion_is_scoped_and_repeatable() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let first = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let other = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    first.insert(&record(0, "one"))?;
    let entry = record(1, "two");
    other.insert(&entry)?;
    first.delete()?;
    first.delete()?;
    assert!(first.list()?.is_empty());
    assert_eq!(other.read(&entry.handle)?, entry);
    Ok(())
}

#[test]
fn corruption_is_not_silently_ignored() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let store = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let entry = record(0, "hello");
    store.insert(&entry)?;
    fs::write(store.path_for_handle(&entry.handle)?, b"not json")?;
    assert!(store.list().is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn new_files_and_directories_are_private() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir()?;
    let store = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let entry = record(0, "private");
    store.insert(&entry)?;
    assert_eq!(
        fs::metadata(&store.directory)?.permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(store.path_for_handle(&entry.handle)?)?
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    Ok(())
}

#[test]
fn projection_restores_other_text_and_counts_estimated_savings() -> io::Result<()> {
    let source = "before æøå middle after";
    let mut entry = record(0, "æøå");
    entry.item_id = "message".into();
    entry.start_byte = source.find("æøå").unwrap();
    entry.end_byte = entry.start_byte + entry.text.len();
    entry.source_sha256 = text_sha256(source);
    let mut second = record(0, "after");
    second.item_id = entry.item_id.clone();
    second.start_byte = source.find("after").unwrap();
    second.end_byte = second.start_byte + second.text.len();
    second.source_sha256 = text_sha256(source);
    let (projected, savings) = project_text(
        source,
        "message",
        "user",
        0,
        &[entry.clone(), second.clone()],
    )?;
    assert_eq!(
        projected,
        format!(
            "before {} middle {}",
            entry.placeholder(),
            second.placeholder()
        )
    );
    assert_eq!(savings.saved_tokens(), 160);
    assert_eq!(savings.spans, 2);
    assert_eq!(
        project_text("changed", "message", "user", 0, &[entry])?.0,
        "changed"
    );
    Ok(())
}

#[test]
fn projection_rejects_overlaps_and_invalid_utf8_boundaries() {
    let source = "æøå";
    let mut first = record(0, "æø");
    first.item_id = "message".into();
    first.source_sha256 = text_sha256(source);
    let mut overlap = first.clone();
    overlap.handle = Uuid::new_v4().to_string();
    assert!(project_text(source, "message", "user", 0, &[first.clone(), overlap]).is_err());
    first.start_byte = 1;
    first.end_byte = 3;
    first.text = "xx".into();
    first.text_sha256 = text_sha256(&first.text);
    assert!(project_text(source, "message", "user", 0, &[first]).is_err());
}

#[cfg(unix)]
#[test]
fn rejects_unsafe_directory_permissions_and_symlinks() -> io::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let home = tempfile::tempdir()?;
    let thread = Uuid::new_v4().to_string();
    let store = ArchiveStore::new(home.path(), &thread)?;
    let parent = home.path().join(STORE_DIRECTORY);
    fs::create_dir(&parent)?;
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o755))?;
    assert!(store.insert(&record(0, "private")).is_err());
    assert!(store.list().is_err());
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o700))?;
    let elsewhere = tempfile::tempdir()?;
    symlink(elsewhere.path(), &store.directory)?;
    assert!(store.insert(&record(0, "private")).is_err());
    assert!(store.list().is_err());
    assert!(store.delete().is_err());
    assert!(elsewhere.path().exists());
    Ok(())
}

#[test]
fn detects_changed_archived_text() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let store = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let entry = record(0, "hello");
    store.insert(&entry)?;
    let mut altered = entry.clone();
    altered.text = "world".into();
    fs::write(
        store.record_path(&entry.handle)?,
        serde_json::to_vec(&altered)?,
    )?;
    assert!(store.read(&entry.handle).is_err());
    Ok(())
}

#[test]
fn fork_copy_is_scoped_and_independent() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let source = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let destination = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let included = record(0, "include");
    let excluded = record(1, "exclude");
    source.insert(&included)?;
    source.insert(&excluded)?;
    assert_eq!(
        copy_selected(
            &source,
            &destination,
            std::slice::from_ref(&included.handle)
        )?,
        1
    );
    assert_eq!(destination.list()?, vec![included.clone()]);
    assert!(
        copy_selected(
            &source,
            &destination,
            std::slice::from_ref(&excluded.handle)
        )
        .is_err()
    );
    source.delete()?;
    assert_eq!(destination.read(&included.handle)?, included);
    Ok(())
}

#[test]
fn deletion_refuses_unrelated_or_corrupt_entries_without_deleting_valid_archives() -> io::Result<()>
{
    let home = tempfile::tempdir()?;
    let store = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let entry = record(0, "important");
    store.insert(&entry)?;
    let unrelated = store.directory.join("user-notes.txt");
    fs::write(&unrelated, "keep me")?;
    assert!(store.delete().is_err());
    assert_eq!(store.read(&entry.handle)?, entry);
    assert_eq!(fs::read_to_string(&unrelated)?, "keep me");
    fs::remove_file(unrelated)?;
    let corrupt = store.directory.join(format!("{}.json", Uuid::new_v4()));
    fs::write(&corrupt, b"corrupt")?;
    assert!(store.delete().is_err());
    assert_eq!(store.read(&entry.handle)?, entry);
    assert!(corrupt.exists());
    Ok(())
}

#[test]
fn deletion_removes_our_crash_leftover_temporary_files() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let store = ArchiveStore::new(home.path(), &Uuid::new_v4().to_string())?;
    let entry = record(0, "important");
    store.insert(&entry)?;
    let temporary = store.directory.join(format!(".{}.tmp", Uuid::new_v4()));
    fs::write(&temporary, b"partial")?;
    store.delete()?;
    assert!(!temporary.exists());
    assert!(store.list()?.is_empty());
    Ok(())
}
