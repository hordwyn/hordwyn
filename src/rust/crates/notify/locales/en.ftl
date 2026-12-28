# Notification texts (D-17). One title and body per event of the catalogue; a channel can
# get its own text with `<event>-<channel>-title` / `-body`. `$product` is the brand name.

digest-title = { $count ->
    [one] One notification
   *[other] { $count } notifications
}

release-item_released-title = { $title } is out
release-item_released-body = { $title } has been released.
release-episode-title = { $count ->
    [one] New episode of { $title }
   *[other] { $count } new episodes of { $title }
}
release-episode-body = { $count ->
    [one] Season { $season }, episode { $episode } of { $title } is out.
   *[other] { $count } episodes of { $title } are out, from season { $season }, episode { $episode }.
}
release-chapter-title = New chapter of { $title }
release-chapter-body = Chapter { $number } of { $title } is out.
release-date_changed-title = New release date for { $title }
release-date_changed-body = { $title } now comes out on { $date }.

library-status_changed-title = { $title } changed
library-status_changed-body = { $title } in { $list } is now: { $status }.
library-metadata_changed-title = { $title } was updated
library-metadata_changed-body = The details of { $title } changed.

social-link_request-title = { $from } says you are "{ $companion }"
social-link_request-body = Confirm on the People page that you are "{ $companion }" for { $from }.
social-link_accepted-title = { $user } accepted your link
social-link_accepted-body = "{ $companion }" on your People page is now linked to { $user }.
social-session_shared-title = { $owner } logged { $title } with you
social-session_shared-body = See it in your history and copy it to your log if you like.
social-session_copied-title = { $owner } logged { $title } with you
social-session_copied-body = It is in your log now. Undo in the inbox takes it out again.
social-share_offer-title = { $owner } logged { $count ->
    [one] a session
   *[other] { $count } sessions
} with you before
social-share_offer-body = Choose on the People page which of them to add to your log.
social-list_shared-title = { $owner } shared a list
social-list_shared-body = { $owner } shared the list "{ $list }" with you.

boardgame-loan_due-title = { $title } is due back
boardgame-loan_due-body = { $companion } should return { $title } on { $date }.
boardgame-loan_overdue-title = { $title } is overdue
boardgame-loan_overdue-body = { $companion } was to return { $title } on { $date }.
boardgame-wishlist_owned-title = { $user } owns { $title }
boardgame-wishlist_owned-body = { $title } from your wishlist is in { $user }'s collection.

integration-play_recorded-title = Recorded: { $title }
integration-play_recorded-body = { $source } reported that you finished { $title }.
integration-failing-title = { $name } is failing
integration-failing-body = The integration { $name } stopped working: { $error }
integration-connection_refused-title = { $server } refused the key
integration-connection_refused-body = { $server } no longer accepts the key of your connection. Remove it in Settings > Integrations and connect again with a new key.

import-finished-title = Import finished
import-finished-body = { $imported ->
    [one] One entry imported
   *[other] { $imported } entries imported
}, { $errors ->
    [one] one row with problems.
   *[other] { $errors } rows with problems.
}
import-failed-title = Import failed
import-failed-body = The import stopped: { $error }
account-authenticator_reset-title = Your authenticator was removed
account-authenticator_reset-body = { $by } removed the authenticator app from your account. Set up a new one under Settings > Account.
account-sign_in_unlinked-title = { $provider } no longer signs you in
account-sign_in_unlinked-body = { $by } unlinked { $provider } from your account. Ask your admin if this was not expected.


admin-storage_high-title = Storage almost full
admin-storage_high-body = { $used } of { $cap } used.
admin-storage_full-title = Storage full
admin-storage_full-body = { $used } of { $cap } used; new images are not stored.
admin-connector_down-title = { $connector } is unavailable
admin-connector_down-body = Requests to { $connector } are paused after repeated failures.
admin-signup-title = New account: { $username }
admin-signup-body = { $name } ({ $username }) created an account on { $product }.
admin-job_backlog-title = Jobs are piling up
admin-job_backlog-body = { $count ->
    [one] One job is waiting in the { $lane } lane.
   *[other] { $count } jobs are waiting in the { $lane } lane.
}
admin-source_requested-title = Data source requested: { $source }
admin-source_requested-body = { $user } asked for { $source } to be set up. Add it under Admin > Data sources.
admin-local_sign_in-title = Local sign-in used: { $username }
admin-local_sign_in-body = Local sign-in used by { $username } from { $address }. Check the audit log if this was not you.

test-title = Test from { $product }
test-body = The channel "{ $name }" works.
sign_in_link-title = Your sign-in link for { $product }
sign_in_link-body = Someone signing in with { $provider } asked to link it to the account { $username } on { $product }. If that was you, open this link in the same browser within { $minutes } minutes:

    { $url }

    If it was not you, ignore this message; nothing changes.


# The name of an item whose source data expired and was removed (catalog retention); it is
# fetched again once the source answers.
item_unavailable-title = Title unavailable - source data expired
