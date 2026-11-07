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
