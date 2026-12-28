mod common;

use app::AppError;
use domain::list::Visibility;
use testkit::TestEnv;

#[tokio::test]
async fn list_lifecycle() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (_, other) = common::user(&env, "bob").await;
    let a = common::item(&env.app, "movie", "A").await;
    let b = common::item(&env.app, "book", "B").await;

    let list = env
        .app
        .create_list(me, "Favourites", None, Visibility::Private)
        .await
        .unwrap();
    env.app.add_to_list(me, list.id, a.id, None).await.unwrap();
    env.app
        .add_to_list(me, list.id, b.id, Some("gift idea".into()))
        .await
        .unwrap();
    env.app.add_to_list(me, list.id, a.id, None).await.unwrap();
    env.app.move_in_list(me, list.id, b.id, 0).await.unwrap();
    let l = env.app.list(me, list.id).await.unwrap();
    assert_eq!(
        l.items.iter().map(|i| i.item_id).collect::<Vec<_>>(),
        vec![b.id, a.id]
    );

    let err = env
        .app
        .add_to_list(other, list.id, a.id, None)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Forbidden), "{err:?}");
    assert!(matches!(
        env.app.list(other, list.id).await,
        Err(AppError::Forbidden)
    ));

    env.app
        .update_list(
            me,
            list.id,
            Some("Best".into()),
            None,
            Some(Visibility::Instance),
        )
        .await
        .unwrap();
    assert_eq!(env.app.list(other, list.id).await.unwrap().name, "Best");

    env.app.remove_from_list(me, list.id, a.id).await.unwrap();
    env.app.delete_list(me, list.id).await.unwrap();
    assert!(matches!(
        env.app.list(me, list.id).await,
        Err(AppError::NotFound(_))
    ));
}

#[tokio::test]
async fn link_shared_lists_are_read_by_token_only() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (_, other) = common::user(&env, "bob").await;
    let list = env
        .app
        .create_list(me, "Picks", None, Visibility::Private)
        .await
        .unwrap();
    let token = env.app.share_list(me, list.id).await.unwrap();
    assert_ne!(token, "");
    assert_eq!(env.app.list_by_token(&token).await.unwrap().id, list.id);
    // the token, not the id, grants access
    assert!(matches!(
        env.app.list(other, list.id).await,
        Err(AppError::Forbidden)
    ));
    assert!(matches!(
        env.app.share_list(other, list.id).await,
        Err(AppError::Forbidden)
    ));
    // sharing again rotates the token
    let rotated = env.app.share_list(me, list.id).await.unwrap();
    assert_ne!(rotated, token);
    assert!(matches!(
        env.app.list_by_token(&token).await,
        Err(AppError::NotFound(_))
    ));
    // back to private revokes the link
    env.app
        .update_list(me, list.id, None, None, Some(Visibility::Private))
        .await
        .unwrap();
    assert!(matches!(
        env.app.list_by_token(&rotated).await,
        Err(AppError::NotFound(_))
    ));
}

/// WP3-6 (design.md 5.10): the share dialog's three choices. "Anyone with the link" makes a
/// link and keeps it while it stays chosen; asking for a new link replaces it; "Private"
/// revokes it, so the old link finds nothing.
#[tokio::test]
async fn visibility_transitions_make_keep_replace_and_revoke_the_link() {
    use domain::list::VisibilityChoice;
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (_, other) = common::user(&env, "bob").await;
    let list = env
        .app
        .create_list(me, "Picks", None, Visibility::Private)
        .await
        .unwrap();

    let l = env
        .app
        .set_list_visibility(me, list.id, VisibilityChoice::Instance, false)
        .await
        .unwrap();
    assert_eq!(l.visibility, Visibility::Instance);
    assert_eq!(env.app.list(other, list.id).await.unwrap().id, list.id);

    let l = env
        .app
        .set_list_visibility(me, list.id, VisibilityChoice::Link, false)
        .await
        .unwrap();
    let Visibility::Link { token: first } = l.visibility.clone() else {
        panic!("{l:?}");
    };
    assert!(matches!(
        env.app.list(other, list.id).await,
        Err(AppError::Forbidden)
    ));
    // saving the same choice again keeps the link people already have
    let l = env
        .app
        .set_list_visibility(me, list.id, VisibilityChoice::Link, false)
        .await
        .unwrap();
    assert_eq!(
        l.visibility,
        Visibility::Link {
            token: first.clone()
        }
    );
    // a new link replaces the old one
    let l = env
        .app
        .set_list_visibility(me, list.id, VisibilityChoice::Link, true)
        .await
        .unwrap();
    let Visibility::Link { token: second } = l.visibility.clone() else {
        panic!("{l:?}");
    };
    assert_ne!(first, second);
    assert!(matches!(
        env.app.list_by_token(&first).await,
        Err(AppError::NotFound(_))
    ));
    // private again revokes it
    env.app
        .set_list_visibility(me, list.id, VisibilityChoice::Private, false)
        .await
        .unwrap();
    assert!(matches!(
        env.app.list_by_token(&second).await,
        Err(AppError::NotFound(_))
    ));
    assert!(matches!(
        env.app
            .set_list_visibility(other, list.id, VisibilityChoice::Instance, false)
            .await,
        Err(AppError::Forbidden)
    ));
}

/// "Shared with me" holds the instance-visible lists of linked people; "On this instance"
/// every instance-visible list of others; private and link-shared lists are in neither.
#[tokio::test]
async fn shared_with_me_and_on_this_instance() {
    use domain::list::VisibilityChoice;
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (bob_user, bob) = common::user(&env, "bob").await;
    let (_, carl) = common::user(&env, "carl").await;
    let c = env.app.create_companion(me, "Bob").await.unwrap();
    let req = env.app.request_link(me, c.id, bob_user.id).await.unwrap();
    env.app.accept_link(bob, req.id).await.unwrap();

    let make = |who, name: &'static str, v| {
        let app = &env.app;
        async move {
            let l = app
                .create_list(who, name, None, Visibility::Private)
                .await
                .unwrap();
            app.set_list_visibility(who, l.id, v, false).await.unwrap()
        }
    };
    let bobs = make(bob, "Bob's picks", VisibilityChoice::Instance).await;
    let carls = make(carl, "Carl's picks", VisibilityChoice::Instance).await;
    make(carl, "Carl's secret", VisibilityChoice::Private).await;
    make(bob, "Bob's link", VisibilityChoice::Link).await;
    make(me, "Mine", VisibilityChoice::Instance).await;

    let ids = |ls: Vec<domain::list::List>| ls.into_iter().map(|l| l.id).collect::<Vec<_>>();
    assert_eq!(
        ids(env.app.lists_shared_with_me(me).await.unwrap()),
        vec![bobs.id]
    );
    let mut here = ids(env.app.lists_on_instance(me).await.unwrap());
    here.sort();
    let mut want = vec![bobs.id, carls.id];
    want.sort();
    assert_eq!(here, want);
    // Bob sees Alice's list as shared with him: linking works both ways
    let names: Vec<String> = env
        .app
        .lists_shared_with_me(bob)
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(names, vec!["Mine".to_string()]);
}

/// "Add all to my library" adds what is not there yet and counts both.
#[tokio::test]
async fn add_all_to_my_library() {
    use domain::list::VisibilityChoice;
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (_, other) = common::user(&env, "bob").await;
    let a = common::item(&env.app, "movie", "A").await;
    let b = common::item(&env.app, "book", "B").await;
    let list = env
        .app
        .create_list(me, "Picks", None, Visibility::Private)
        .await
        .unwrap();
    env.app.add_to_list(me, list.id, a.id, None).await.unwrap();
    env.app.add_to_list(me, list.id, b.id, None).await.unwrap();
    assert!(matches!(
        env.app.add_list_to_library(other, list.id, None).await,
        Err(AppError::Forbidden)
    ));
    env.app
        .set_list_visibility(me, list.id, VisibilityChoice::Instance, false)
        .await
        .unwrap();
    env.app.add_to_library(other, a.id, None).await.unwrap();
    assert_eq!(
        env.app
            .add_list_to_library(other, list.id, None)
            .await
            .unwrap(),
        (1, 1)
    );
    assert_eq!(
        env.app
            .add_list_to_library(other, list.id, None)
            .await
            .unwrap(),
        (0, 2)
    );
    let l = env
        .app
        .set_list_visibility(me, list.id, VisibilityChoice::Link, false)
        .await
        .unwrap();
    let Visibility::Link { token } = l.visibility else {
        panic!("not a link");
    };
    let (_, carl) = common::user(&env, "carl").await;
    assert_eq!(
        env.app
            .add_shared_list_to_library(carl, &token, None)
            .await
            .unwrap(),
        (2, 0)
    );
}

async fn done(env: &TestEnv, who: domain::user::Actor, item: domain::ids::ItemId) {
    env.app
        .set_status(who, item, domain::kind::Status::completed(), None)
        .await
        .unwrap();
}

/// T1, T2: a numbered list counts the core items a viewer has done and names the next; an
/// optional item counts for nobody.
#[tokio::test]
async fn a_numbered_list_shows_each_viewer_their_progress() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (_, other) = common::user(&env, "bob").await;
    let one = common::item(&env.app, "movie", "One").await;
    let two = common::item(&env.app, "movie", "Two").await;
    let extra = common::item(&env.app, "movie", "Extra").await;
    let three = common::item(&env.app, "movie", "Three").await;
    let list = env
        .app
        .create_list(me, "Order", None, Visibility::Instance)
        .await
        .unwrap();
    for i in [&one, &two, &extra, &three] {
        env.app.add_to_list(me, list.id, i.id, None).await.unwrap();
    }
    let list = env.app.set_list_numbered(me, list.id, true).await.unwrap();
    assert!(list.numbered);
    assert!(matches!(
        env.app.set_list_numbered(other, list.id, false).await,
        Err(AppError::Forbidden)
    ));
    let list = env
        .app
        .set_list_item_optional(me, list.id, extra.id, true)
        .await
        .unwrap();
    assert!(list.items[2].optional);
    assert!(
        env.app
            .set_list_item_optional(me, list.id, domain::ids::ItemId(uuid::Uuid::nil()), true)
            .await
            .is_err()
    );
    done(&env, me, one.id).await;
    done(&env, me, extra.id).await;
    let mine = env.app.list_progress(me, &list).await.unwrap();
    assert_eq!((mine.done, mine.total, mine.next), (1, 3, Some(two.id)));
    let theirs = env.app.list_progress(other, &list).await.unwrap();
    assert_eq!((theirs.done, theirs.next), (0, Some(one.id)));
}

/// T2: "Add to my library" as a checklist adds only the ticked items, as Planned, and
/// refuses an item that is not on the list.
#[tokio::test]
async fn the_checklist_adds_only_the_ticked_items() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (_, other) = common::user(&env, "bob").await;
    let a = common::item(&env.app, "movie", "A").await;
    let b = common::item(&env.app, "movie", "B").await;
    let c = common::item(&env.app, "movie", "C").await;
    let list = env
        .app
        .create_list(me, "Picks", None, Visibility::Instance)
        .await
        .unwrap();
    for i in [&a, &b] {
        env.app.add_to_list(me, list.id, i.id, None).await.unwrap();
    }
    assert!(
        env.app
            .add_list_to_library(other, list.id, Some(&[a.id, c.id]))
            .await
            .is_err(),
        "C is not on the list"
    );
    assert_eq!(
        env.app
            .add_list_to_library(other, list.id, Some(&[b.id]))
            .await
            .unwrap(),
        (1, 0)
    );
    assert!(env.app.entry(other, a.id).await.unwrap().is_none());
    let e = env.app.entry(other, b.id).await.unwrap().unwrap();
    assert_eq!(e.status.value.as_str(), "planned");
}

/// T3, review H-1: a saved copy remembers its origin; the page compares it with the
/// original when read and the person takes the ticked differences.
#[tokio::test]
async fn a_saved_copy_compares_with_its_original_and_takes_ticked_changes() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (_, other) = common::user(&env, "bob").await;
    let a = common::item(&env.app, "movie", "A").await;
    let b = common::item(&env.app, "movie", "B").await;
    let c = common::item(&env.app, "movie", "C").await;
    let list = env
        .app
        .create_list(me, "Saga", Some("in order".into()), Visibility::Private)
        .await
        .unwrap();
    env.app.add_to_list(me, list.id, a.id, None).await.unwrap();
    env.app.add_to_list(me, list.id, b.id, None).await.unwrap();
    env.app.set_list_numbered(me, list.id, true).await.unwrap();
    env.app
        .set_list_item_optional(me, list.id, b.id, true)
        .await
        .unwrap();
    assert!(
        matches!(
            env.app.copy_list(other, list.id).await,
            Err(AppError::Forbidden)
        ),
        "a private list cannot be copied by others"
    );
    env.app
        .update_list(me, list.id, None, None, Some(Visibility::Instance))
        .await
        .unwrap();
    let copy = env.app.copy_list(other, list.id).await.unwrap();
    assert_eq!(copy.owner, other.user_id);
    assert_eq!((copy.name.as_str(), copy.numbered), ("Saga", true));
    assert_eq!(copy.description.as_deref(), Some("in order"));
    assert_eq!(copy.visibility, Visibility::Private);
    assert!(copy.items[1].optional);
    assert_eq!(
        copy.origin,
        Some(domain::list::ListOrigin::List {
            id: list.id,
            token: None
        })
    );
    let same = env
        .app
        .compare_with_origin(other, &copy)
        .await
        .unwrap()
        .unwrap();
    assert!(same.diff.is_empty());
    assert_eq!(same.original_name, "Saga");

    // the original changes: C added, A removed
    env.app.add_to_list(me, list.id, c.id, None).await.unwrap();
    env.app.remove_from_list(me, list.id, a.id).await.unwrap();
    let copy = env.app.list(other, copy.id).await.unwrap();
    let cmp = env
        .app
        .compare_with_origin(other, &copy)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cmp.diff.added, vec![c.id]);
    assert_eq!(cmp.diff.removed, vec![a.id]);
    // nobody else sees a comparison of the copy
    assert!(
        env.app
            .compare_with_origin(me, &copy)
            .await
            .unwrap()
            .is_none()
    );

    // only C is ticked; A stays
    let (copy, added, removed) = env
        .app
        .take_from_origin(other, copy.id, &[c.id, a.id], &[])
        .await
        .unwrap();
    assert_eq!((added, removed), (1, 0));
    let order: Vec<_> = copy.items.iter().map(|i| i.item_id).collect();
    assert_eq!(order, vec![a.id, b.id, c.id]);

    // the original goes private: no comparison, nothing to take
    env.app
        .update_list(me, list.id, None, None, Some(Visibility::Private))
        .await
        .unwrap();
    assert!(
        env.app
            .compare_with_origin(other, &copy)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        env.app
            .take_from_origin(other, copy.id, &[], &[a.id])
            .await
            .is_err()
    );
}

/// A list opened by its link can be saved; the copy compares while the link stands.
#[tokio::test]
async fn a_link_shared_list_is_saved_and_compared_by_its_link() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (_, other) = common::user(&env, "bob").await;
    let a = common::item(&env.app, "movie", "A").await;
    let list = env
        .app
        .create_list(me, "Picks", None, Visibility::Private)
        .await
        .unwrap();
    env.app.add_to_list(me, list.id, a.id, None).await.unwrap();
    let token = env.app.share_list(me, list.id).await.unwrap();
    let copy = env.app.copy_shared_list(other, &token).await.unwrap();
    assert!(
        env.app
            .compare_with_origin(other, &copy)
            .await
            .unwrap()
            .is_some()
    );
    // a new link stops the comparison
    env.app.share_list(me, list.id).await.unwrap();
    assert!(
        env.app
            .compare_with_origin(other, &copy)
            .await
            .unwrap()
            .is_none()
    );
}

/// T4: a list file holds ids and titles; on import, rows that match nothing stay as
/// unresolved with their title, and finding the item by hand takes the row's place.
#[tokio::test]
async fn list_files_go_out_and_come_back_with_unresolved_rows() {
    use domain::list::{ListFile, ListFileItem, ListOrigin};
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let (_, other) = common::user(&env, "bob").await;
    let a = common::item(&env.app, "movie", "A").await;
    let b = common::item(&env.app, "book", "B").await;
    let list = env
        .app
        .create_list(me, "Mixed", Some("two kinds".into()), Visibility::Private)
        .await
        .unwrap();
    env.app
        .add_to_list(me, list.id, a.id, Some("first".into()))
        .await
        .unwrap();
    env.app.add_to_list(me, list.id, b.id, None).await.unwrap();
    let list = env
        .app
        .set_list_item_optional(me, list.id, b.id, true)
        .await
        .unwrap();
    let mut file = env.app.list_file(&list).await.unwrap();
    assert_eq!((file.format.as_str(), file.version), ("list-export", 1));
    assert_eq!(file.items[0].ids, vec!["test:A".to_string()]);
    assert_eq!(file.items[0].note.as_deref(), Some("first"));
    assert!(file.items[1].optional);
    // an id of another kind does not match (an isbn matches inside its kind only)
    file.items.push(ListFileItem {
        ids: vec!["test:A".into()],
        kind: "show".into(),
        title: "Not A".into(),
        year: None,
        note: None,
        optional: false,
    });
    file.items.push(ListFileItem {
        ids: vec!["tmdb:999".into()],
        kind: "movie".into(),
        title: "Gone".into(),
        year: Some(2001),
        note: None,
        optional: false,
    });
    let text = serde_json::to_string(&file).unwrap();
    let back: ListFile = serde_json::from_str(&text).unwrap();
    let imported = env.app.import_list_file(other, &back).await.unwrap();
    assert_eq!(imported.owner, other.user_id);
    assert_eq!(imported.origin, Some(ListOrigin::File));
    assert_eq!(imported.items.len(), 2);
    assert!(imported.items[1].optional);
    let titles: Vec<&str> = imported
        .unresolved
        .iter()
        .map(|u| u.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Not A", "Gone"]);
    // unresolved rows go out again with the file
    assert_eq!(env.app.list_file(&imported).await.unwrap().items.len(), 4);
    // found by hand: the row of the same kind and title goes
    let gone = common::item(&env.app, "movie", "Gone").await;
    let l = env
        .app
        .add_to_list(other, imported.id, gone.id, None)
        .await
        .unwrap();
    assert_eq!(l.unresolved.len(), 1);
    let l = env.app.remove_unresolved(other, l.id, 0).await.unwrap();
    assert_eq!(l.unresolved, Vec::new());
    assert!(env.app.remove_unresolved(other, l.id, 0).await.is_err());

    // a row without a known id matches the one item of its kind with its title and year
    let by_title = ListFileItem {
        ids: Vec::new(),
        kind: "book".into(),
        title: "b".into(),
        year: Some(1999),
        note: None,
        optional: false,
    };
    assert_eq!(
        env.app
            .item_for_file_row(&by_title)
            .await
            .unwrap()
            .map(|i| i.id),
        Some(b.id)
    );
    let other_year = ListFileItem {
        year: Some(1950),
        ..by_title
    };
    assert!(
        env.app
            .item_for_file_row(&other_year)
            .await
            .unwrap()
            .is_none()
    );
    let newer = ListFile { version: 2, ..back };
    assert!(env.app.import_list_file(other, &newer).await.is_err());
}

/// T7 "Next in order": the next core item of a numbered list the person started.
#[tokio::test]
async fn next_in_order_names_the_next_part_of_a_started_numbered_list() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "alice").await;
    let one = common::item(&env.app, "movie", "One").await;
    let side = common::item(&env.app, "movie", "Side").await;
    let two = common::item(&env.app, "movie", "Two").await;
    let list = env
        .app
        .create_list(me, "Saga", None, Visibility::Private)
        .await
        .unwrap();
    for i in [&one, &side, &two] {
        env.app.add_to_list(me, list.id, i.id, None).await.unwrap();
    }
    env.app
        .set_list_item_optional(me, list.id, side.id, true)
        .await
        .unwrap();
    let none = std::collections::HashSet::new();
    done(&env, me, one.id).await;
    assert!(
        env.app.next_in_order(me, &none).await.unwrap().is_empty(),
        "a plain list has no order"
    );
    env.app.set_list_numbered(me, list.id, true).await.unwrap();
    let next = env.app.next_in_order(me, &none).await.unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!((next[0].item, next[0].list_name.as_str()), (two.id, "Saga"));
    let skip = [two.id].into_iter().collect();
    assert_eq!(env.app.next_in_order(me, &skip).await.unwrap(), Vec::new());
    done(&env, me, two.id).await;
    assert_eq!(env.app.next_in_order(me, &none).await.unwrap(), Vec::new());
}
