use super::*;
use std::os::unix::fs::symlink;

#[test]
fn symlinked_workspace_ancestor_allows_in_repo_nonexistent_paths_and_blocks_escapes() {
    let tmp = tempfile::tempdir().unwrap();
    let real_parent = tmp.path().join("private/var");
    let real_repo = real_parent.join("repo");
    let outside_dir = tmp.path().join("outside");
    let server_home = tmp.path().join("server-home");
    let worktree = server_home.join("worktrees/wt1");
    std::fs::create_dir_all(&real_repo).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::create_dir_all(&worktree).unwrap();

    let sym_parent = tmp.path().join("var");
    symlink(&real_parent, &sym_parent).unwrap();
    let sym_repo = sym_parent.join("repo");
    symlink(&outside_dir, real_repo.join("escape")).unwrap();

    // Non-existent embedded resource URI under symlinked workspace root (macOS /var -> /private/var).
    let embedded_ok = PromptAttachment::File {
        path: format!("{}/notes.txt", sym_repo.display()),
        name: Some("notes.txt".to_string()),
        uri: Some(format!("file://{}/notes.txt", sym_repo.display())),
        mime_type: Some("text/plain".to_string()),
        content: Some("embedded context note".to_string()),
    };
    assert!(
        validate_attachments(&sym_repo, &server_home, std::slice::from_ref(&embedded_ok)).is_ok()
    );

    // Non-existent diff path under symlinked workspace root.
    let diff_ok = PromptAttachment::Diff {
        path: Some(format!("{}/new_file.rs", sym_repo.display())),
        label: None,
        patch: None,
    };
    assert!(validate_attachments(&sym_repo, &server_home, &[diff_ok]).is_ok());

    // Worktree rebasing handles non-existent files referenced via symlinked ancestor.
    let mut to_rebase = vec![embedded_ok];
    rebase_attachments_for_worktree(&real_repo, &worktree, &mut to_rebase);
    let canon_wt = std::fs::canonicalize(&worktree).unwrap();
    match &to_rebase[0] {
        PromptAttachment::File { path, uri, .. } => {
            assert_eq!(path, "notes.txt");
            assert_eq!(
                uri.as_deref(),
                Some(format!("file://{}/notes.txt", canon_wt.display()).as_str())
            );
        }
        other => panic!("unexpected attachment variant: {other:?}"),
    }

    // Symlink inside repo pointing outside must still be rejected for non-existent children.
    let escape_symlink = PromptAttachment::File {
        path: format!("{}/escape/secret.txt", sym_repo.display()),
        name: None,
        uri: Some(format!("file://{}/escape/secret.txt", sym_repo.display())),
        mime_type: None,
        content: Some("x".to_string()),
    };
    assert!(validate_attachments(&sym_repo, &server_home, &[escape_symlink]).is_err());

    // Parent directory traversal in non-existent URI tail must still be rejected.
    let parent_traversal = PromptAttachment::File {
        path: "notes.txt".to_string(),
        name: None,
        uri: Some(format!(
            "file://{}/nonexistent/../../outside/secret.txt",
            sym_repo.display()
        )),
        mime_type: None,
        content: Some("x".to_string()),
    };
    assert!(validate_attachments(&sym_repo, &server_home, &[parent_traversal]).is_err());

    // Sensitive .git directory under symlinked root must still be rejected.
    let sensitive = PromptAttachment::File {
        path: format!("{}/.git/hooks/pre-commit", sym_repo.display()),
        name: None,
        uri: Some(format!(
            "file://{}/.git/hooks/pre-commit",
            sym_repo.display()
        )),
        mime_type: None,
        content: Some("x".to_string()),
    };
    assert!(validate_attachments(&sym_repo, &server_home, &[sensitive]).is_err());
}
