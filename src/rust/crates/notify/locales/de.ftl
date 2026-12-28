# Benachrichtigungstexte (D-17), siehe en.ftl.

digest-title = { $count ->
    [one] Eine Benachrichtigung
   *[other] { $count } Benachrichtigungen
}

release-item_released-title = { $title } ist erschienen
release-item_released-body = { $title } ist jetzt erschienen.
release-episode-title = { $count ->
    [one] Neue Folge von { $title }
   *[other] { $count } neue Folgen von { $title }
}
release-episode-body = { $count ->
    [one] Staffel { $season }, Folge { $episode } von { $title } ist da.
   *[other] { $count } Folgen von { $title } sind da, ab Staffel { $season }, Folge { $episode }.
}
release-chapter-title = Neues Kapitel von { $title }
release-chapter-body = Kapitel { $number } von { $title } ist da.
release-date_changed-title = Neuer Termin für { $title }
release-date_changed-body = { $title } erscheint jetzt am { $date }.

library-status_changed-title = { $title } hat sich geändert
library-status_changed-body = { $title } in { $list } ist jetzt: { $status }.
library-metadata_changed-title = { $title } wurde aktualisiert
library-metadata_changed-body = Die Angaben zu { $title } haben sich geändert.

social-link_request-title = { $from } sagt, du bist "{ $companion }"
social-link_request-body = Bestätige auf der Seite Personen, dass du "{ $companion }" bei { $from } bist.
social-link_accepted-title = { $user } hat die Verknüpfung angenommen
social-link_accepted-body = "{ $companion }" auf deiner Seite Personen ist jetzt mit { $user } verknüpft.
social-session_shared-title = { $owner } hat { $title } mit dir erfasst
social-session_shared-body = Du findest es in deinem Verlauf und kannst es in dein Protokoll kopieren.
social-session_copied-title = { $owner } hat { $title } mit dir erfasst
social-session_copied-body = Es steht jetzt in deinem Protokoll. Rückgängig im Posteingang nimmt es wieder heraus.
social-share_offer-title = { $owner } hat schon { $count ->
    [one] eine Sitzung
   *[other] { $count } Sitzungen
} mit dir erfasst
social-share_offer-body = Wähle auf der Seite Personen, welche davon in dein Protokoll kommen.
social-list_shared-title = { $owner } hat eine Liste geteilt
social-list_shared-body = { $owner } hat die Liste "{ $list }" mit dir geteilt.

boardgame-loan_due-title = { $title } kommt bald zurück
boardgame-loan_due-body = { $companion } soll { $title } am { $date } zurückgeben.
boardgame-loan_overdue-title = { $title } ist überfällig
boardgame-loan_overdue-body = { $companion } sollte { $title } am { $date } zurückgeben.
boardgame-wishlist_owned-title = { $user } besitzt { $title }
boardgame-wishlist_owned-body = { $title } von deiner Wunschliste ist in der Sammlung von { $user }.

integration-play_recorded-title = Erfasst: { $title }
integration-play_recorded-body = { $source } hat gemeldet, dass du { $title } beendet hast.
integration-failing-title = { $name } funktioniert nicht
integration-failing-body = Die Integration { $name } funktioniert nicht mehr: { $error }
integration-connection_refused-title = { $server } lehnt den Schlüssel ab
integration-connection_refused-body = { $server } nimmt den Schlüssel deiner Verbindung nicht mehr an. Entferne sie unter Einstellungen > Integrationen und verbinde dich mit einem neuen Schlüssel neu.

import-finished-title = Import abgeschlossen
import-finished-body = { $imported ->
    [one] Ein Eintrag importiert
   *[other] { $imported } Einträge importiert
}, { $errors ->
    [one] eine Zeile mit Problemen.
   *[other] { $errors } Zeilen mit Problemen.
}
import-failed-title = Import fehlgeschlagen
import-failed-body = Der Import wurde abgebrochen: { $error }
account-authenticator_reset-title = Deine Authenticator-App wurde entfernt
account-authenticator_reset-body = { $by } hat die Authenticator-App von deinem Konto entfernt. Richte unter Einstellungen > Konto eine neue ein.
account-sign_in_unlinked-title = { $provider } meldet dich nicht mehr an
account-sign_in_unlinked-body = { $by } hat { $provider } von deinem Konto getrennt. Frag deinen Admin, falls du das nicht erwartet hast.


admin-storage_high-title = Speicher fast voll
admin-storage_high-body = { $used } von { $cap } belegt.
admin-storage_full-title = Speicher voll
admin-storage_full-body = { $used } von { $cap } belegt; neue Bilder werden nicht gespeichert.
admin-connector_down-title = { $connector } ist nicht erreichbar
admin-connector_down-body = Anfragen an { $connector } pausieren nach wiederholten Fehlern.
admin-signup-title = Neues Konto: { $username }
admin-signup-body = { $name } ({ $username }) hat ein Konto bei { $product } angelegt.
admin-job_backlog-title = Aufgaben stauen sich
admin-job_backlog-body = { $count ->
    [one] Eine Aufgabe wartet in der Spur { $lane }.
   *[other] { $count } Aufgaben warten in der Spur { $lane }.
}
admin-source_requested-title = Datenquelle gewünscht: { $source }
admin-source_requested-body = { $user } bittet darum, { $source } einzurichten. Das geht unter Admin > Datenquellen.
admin-local_sign_in-title = Lokale Anmeldung verwendet: { $username }
admin-local_sign_in-body = { $username } hat sich von { $address } aus lokal angemeldet. Prüfe das Protokoll, falls du das nicht warst.

test-title = Test von { $product }
test-body = Der Kanal "{ $name }" funktioniert.
sign_in_link-title = Dein Anmeldelink für { $product }
sign_in_link-body = Bei einer Anmeldung mit { $provider } wurde darum gebeten, sie mit dem Konto { $username } bei { $product } zu verbinden. Falls du das warst, öffne diesen Link innerhalb von { $minutes } Minuten im selben Browser:

    { $url }

    Falls du das nicht warst, ignoriere diese Nachricht; es ändert sich nichts.


item_unavailable-title = Titel nicht verfügbar - Quelldaten abgelaufen
