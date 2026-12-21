# Hurl UI : matrice des fonctionnalités et des tests

Les lignes décrivent le comportement retenu après les changements de demande.
Les noms entre accents graves sont des filtres de tests Cargo. Une ligne
indique ce que le test vérifie, pas une garantie sur toutes les combinaisons
possibles. Les limites et les essais sur poste réel sont indiqués plus bas.

## Exécuter les contrôles

Depuis la racine du dépôt, avec les [prérequis de développement](../README.md#développement-et-tests) :

```sh
cargo build --locked -p hurl -p hurlfmt
export PATH="$PWD/target/debug:$PATH"
export HURL_CORPUS="$PWD/integration"
hurl --version && hurlfmt --version
cargo +1.100.0 test --locked --manifest-path packages/hurlui/Cargo.toml --workspace -- --test-threads=2 --nocapture
```

Sous Linux avec Mesa Lavapipe et DejaVu, ajouter les tests de rendu :

```sh
export VK_ICD_FILENAMES="$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' -print -quit)"
test -f "$VK_ICD_FILENAMES"
cargo +1.100.0 test --locked --manifest-path packages/hurlui/Cargo.toml visual_regression -- --ignored --nocapture
```

La [CI Linux](../../../.github/workflows/test.yml) exécute ces deux groupes.
Sans les binaires ou le corpus, certains tests signalent `skipping` ou
`skipped` puis retournent sans vérifier le comportement. Contrôler la sortie,
pas seulement le total Cargo. Les tests HTTP utilisent des serveurs locaux.

## Fenêtre, navigation et fichiers

Les [tests GPUI](../src/workspace/tests.rs) montent l'interface de production
avec des profils temporaires. Les [tests de rendu](../src/workspace/tests/visual.rs)
complètent les clics, raccourcis et assertions sur l'état par des images.

| Demande et critère vérifié | Tests automatiques |
|---|---|
| Barre intégrée : commandes Linux alignées en fenêtre compacte, annulation de la fermeture en présence de modifications invalides ou d'une exécution | `integrated_window_controls_protect_unsaved_edits`, `stop_only_one_tab_and_inspect_the_other_after_reindexing` |
| Logo : animation au survol et au retour, versions des deux exécutables, outil absent | `visual_regression_workspace`, `logo_shows_complete_versions_and_reports_a_missing_binary` |
| Deux thèmes, redémarrage, chemin de Hurl détecté sans le figer dans les préférences, options et arguments | `theme_button_alternates_only_light_and_dark`, `preferences_survive_restart`, `visual_regression` |
| Palette : filtrage, validation clavier, annulation | `command_palette_filters_dispatches_and_cancels` |
| Main sur actions de la barre, explorateur, onglets, menus, modes du runner, fichiers de variables et modale ; flèche désactivée, saisie et redimensionnement | `hover_cursor_distinguishes_actions_from_disabled_buttons_and_text` |
| Bordure rose, onglet ouvert sur le contenu, contour gris de la ligne sélectionnée ouvert à droite, lien fichier/formulaire, badges de méthode et compteurs | `visual_regression_workspace`, `guided_request_rows_save_as_hurl` |
| Création à gauche, chevrons conditionnels, activation du voisin et extrémités | `new_tabs_open_on_the_left_and_arrows_reveal_each_neighbour` |
| Glisser avant/après sans changer de document, ordre restauré ; marqueur de 2 px identique des deux côtés d'une jonction | `drag_tabs_before_and_after_without_switching_documents`, `visual_regression` |
| Clic central, fermeture ciblée, croix en haut à droite et pastille à côté du titre | `middle_click_closes_the_target_tab_and_protects_invalid_edits`, `restore_last_run_per_tab_without_replay` |
| Restaurer filtre, regex, ordre, onglet actif, outils et sélection indépendante de l'arbre, sans historique d'édition | `restore_order_and_selection_without_edit_history_or_results`, `restore_filtered_runner_tools_and_independent_tree_selection` |
| Fichiers, dossiers et variables absents : références barrées, retrait au survol, exclusion des variables manquantes et des requêtes disparues | `restore_missing_paths_but_skip_deleted_requests`, `restore_order_and_selection_without_edit_history_or_results`, `visual_regression_missing_history` |
| Dossiers et fichiers dépliés seulement par les chevrons ; tiret sans requête, menu View et visibilité des requêtes | `only_chevrons_toggle_folders_and_files`, `files_without_requests_have_a_dash_until_the_first_request`, `explorer_toggles_files_and_nested_requests` |
| Tri et alignement des fichiers absents dans leur dossier, pastille jaune pulsante des fichiers et dossiers absents, repli, filtre **~~abc~~** combiné à la regex, persistance, retrait et retour sur disque | `missing_files_keep_their_place_and_filter_with_their_parents`, `missing_parent_is_shared_and_refresh_removes_recovered_paths_from_filter`, `visual_regression_missing_history` |
| Runner restauré : fichiers absents après réapplication du filtre, gomme par fichier, sélection et compteurs, indépendance de l'historique de Folders | `restored_runner_keeps_missing_files_filterable_until_cleared` |
| Suppression externe de fichiers, dossiers et variables ; notifications natives pour les `.env` externes | `external_deletions_survive_scans_until_forgotten_or_recreated`, `missing_unopened_file_keeps_its_existing_parent`, `external_variable_deletion_and_recreation_notify_the_ui` |
| Création et ouverture de sous-dossiers sans dupliquer les racines, dépliage et restauration | `create_root_folder_from_toolbar`, `open_folders_groups_descendants_but_not_similar_names` |
| Sélection et défilement après ouverture ou création, branches Hurl uniquement, fond jaune animé et infobulle à la place de Run jusqu'au premier fichier | `open_folder_reveals_only_hurl_branches_and_focuses_new_root`, `create_root_folder_from_toolbar`, `visual_regression_workspace` |
| Recherche récursive en modale depuis la barre et la palette, import des seuls dossiers cochés et annulation sans changer d'onglet | `discover_and_import_only_checked_hurl_folders`, `discover_direct_hurl_folders_without_following_links` |
| Icône remplacée par Run sans déplacer le nom ; actions à droite au survol, Options uniquement sur les dossiers, fermeture de la racine | `tree_swaps_icons_for_run_and_shows_other_actions_on_hover` |
| Racines séparées ; import cURL en modale, annulation et erreur | `roots_have_inset_separators_and_curl_import_is_modal` |
| Barre de défilement, double-clic sur séparateurs, prise en compte des lignes hors écran et des deux dispositions | `explorer_scrollbar_drags_to_the_last_folder`, `double_click_fits_hidden_viewport_rows_and_shrinks_after_collapse`, `folder_results_follow_file_order_when_jobs_finish_out_of_order` |
| Nouveau dossier, fichier et choix de la méthode, requête dans le fichier visé, doublon et maintien du filtre | `create_folder_and_first_request_from_hover`, `new_request_targets_hovered_file_and_reselects_draft`, `cancel_new_file_after_duplicate_name`, `creating_a_file_preserves_the_active_filter` |
| Filtrage immédiat, enregistrement après une pause de saisie ou à la fermeture | `filter_is_applied_immediately_and_saved_on_pause_or_close` |
| Renommage et duplication en modale, fichier, dossier et racine ; déplacement avec confirmation et protection des saisies | `rename_file_folder_and_root_keeps_tabs_and_environment`, `saved_run_follows_rename_but_not_a_duplicate`, `drag_file_cancel_then_confirm`, `drag_folder_requires_saved_descendants` |
| Suppression confirmée d'une requête, d'un fichier ou d'un dossier non ouvert | `deleting_from_hover_confirms_the_unopened_request_file_and_folder` |
| Recherche dans les sources et dans les requêtes repliées, accès à la ligne et diagnostics | `search_sources_and_check_autosaved_diagnostics`, `find_request_in_collapsed_file_and_edit_headers` |

## Édition Hurl

| Demande et critère vérifié | Tests automatiques |
|---|---|
| Lien fichier/formulaire par clic et clavier, champ exact, changement de requête, ligne vide sans fermeture, curseur conservé | `assisted_file_follows_keyboard_navigation_and_unlinks_unmapped_lines`, `assisted_file_keeps_the_linked_field_without_stealing_the_raw_caret` |
| Modification d'un en-tête précis, défilement, saisie incomplète, ouverture en onglet séparé et retour au fichier seul | `assisted_file_edits_the_clicked_header_and_autosaves`, `assisted_file_scrolls_and_protects_incomplete_edits`, `assisted_file_links_failed_test_to_source_without_opening_a_tab` |
| Lignes dynamiques, choix guidés, assertions et options valides pour Hurl | `guided_request_rows_save_as_hurl`, `choose_request_option`, `query_choices_match_hurl_parser`, `predicates_are_the_ones_of_hurl` |
| Aide contextuelle différée, complétion par flèches, Tab, Entrée et Échap, coloration des modèles et commentaires | `hover_assertion_value_opens_contextual_help_without_selecting_a_request`, `complete_a_section_in_the_file_editor`, `navigate_automatic_file_completions`, `color_templates_and_keep_quoted_hashes_out_of_comments` |
| Autosauvegarde, historique caractère par caractère, annulation/rétablissement entre vues et onglets rouverts, conflit externe | `undo_each_keystroke_across_lines_before_and_after_autosave`, `autosave_and_undo_follow_the_file_across_views_and_reopened_tabs`, `edit_one_request_and_protect_external_changes` |
| Formatage manuel annulable, protection des modifications externes et affichage des espaces, tabulations et fins de ligne sans changer le texte | `formatting_a_file_is_undoable_and_protects_external_edits`, `visual_regression_workspace` |
| Préserver les autres requêtes, commentaires, corps multilignes, BOM et fins de ligne | `replace_keeps_other_entries_verbatim`, `multiline_payload_is_kept_verbatim`, `byte_order_mark_is_ignored_and_preserved`, `crlf_is_preserved` |
| Catalogue partagé, recherche et insertion d'options, validation et modifications externes | `catalog_is_valid`, `options_of_the_runner_are_in_the_catalog`, `arguments_follow_the_catalog`, `filter_options_and_insert_at_end`, `options_undo_before_timeout_and_external_changes` |
| Compatibilité de lecture et réécriture avec le parseur de référence | [agrees_with_hurlfmt_on_corpus](../../hurlui_core/tests/corpus.rs) : distinguer les fichiers comparés de ceux rejetés par `hurlfmt` |

Les workspaces Cargo séparés sont vérifiés par les étapes de compilation
distinctes de la CI. La synchronisation du catalogue avec la CLI relève du
[contrôle des fichiers générés](../../../bin/check/generated.sh), pas des captures.

## Exécution, réponses et session

| Demande et critère vérifié | Tests automatiques |
|---|---|
| Exécuter depuis la gouttière ou l'explorateur, sans ouvrir deux fois le fichier | `raw_run_replaces_only_the_method_line_number_after_scrolling`, `run_hovered_file_opens_once_and_executes_the_whole_file` |
| Couleurs GET et POST, point du formulaire, fondu de l'horloge sans décalage et maintien à 500 ms même après la fin du lancement | `visual_regression_workspace` |
| Clic sur dossier sans exécution, fichiers avant les sous-dossiers dans l'arbre et à l'exécution, ouverture d'une requête au survol, conservation du sous-onglet Response | `run_hovered_folder_and_inspect_all_files` |
| Badge et compteur « (no entry) », ouverture d'un fichier au survol, gomme par fichier, restauration des résultats restants | `runner_separates_empty_files_and_clears_only_one_result`, `visual_regression_workspace` |
| Filtre du runner, regex invalide, dossiers repliés, requêtes chaînées | `folder_run_uses_filtered_files_regardless_of_view_and_keeps_chained_requests`, `legacy_preferences_and_nested_options_apply_to_chained_requests` |
| Appui long à 500 ms, modes séquentiel/parallèle, limite des jobs, changement de mode sans lancement, ordre des retours | `hold_folder_run_chooses_mode_without_starting_the_default`, `folder_results_follow_file_order_when_jobs_finish_out_of_order` |
| Arrêt ciblé, fermeture protégée, pas de pastille sur un résultat annulé ou partiel | `stop_only_one_tab_and_inspect_the_other_after_reindexing`, `folder_results_follow_file_order_when_jobs_finish_out_of_order` |
| Comptage par entrée, accord singulier/pluriel, marqueurs vert/bordeaux avant les badges, bandeaux, code HTTP et infobulle de la pastille | `restore_last_run_per_tab_without_replay`, `saved_run_follows_rename_but_not_a_duplicate`, `visual_regression_workspace` |
| Gomme à droite de Run et Send : préserver la saisie, réappliquer le filtre du runner et conserver son mode ; désactivation pendant le lancement | `visual_regression_workspace`, `run_hovered_file_opens_once_and_executes_the_whole_file`, `folder_run_uses_filtered_files_regardless_of_view_and_keeps_chained_requests`, `stop_only_one_tab_and_inspect_the_other_after_reindexing` |
| Pastille : curseur en flèche entre le titre et la pastille, fondu au survol, appui de 500 ms, annulation à la sortie ou au relâchement anticipé, effacement sans activer l'onglet ni restaurer son résultat au redémarrage | `tab_status_has_a_neutral_gap_and_cancels_a_short_or_interrupted_hold`, `visual_regression_workspace`, `restore_last_run_per_tab_without_replay` |
| Rapport réel, Request envoyé, Raw, Pretty body, Raw body, en-têtes répétés, tests, chronologie et console | `send_with_variable_files_and_inspect_response`, `runs_a_file_and_reports_entries`, `run_hovered_folder_and_inspect_all_files` |
| Prévisualisation native et retour au texte, corps invalides, chemins JSON/XML | `preview_response_and_recover_raw_text`, `incomplete_or_invalid_bodies_keep_their_source`, `copy_paths_from_the_rendered_source` |
| Échec : fin de console et lien vers l'assertion dans le formulaire ou le fichier existant | `failed_request_shows_console_tail_and_links_tests_to_assertions`, `assisted_file_links_failed_test_to_source_without_opening_a_tab`, `run_hovered_folder_and_inspect_all_files` |
| Waterfall : intervalles, réutilisation de connexions, phases contiguës et survolables de 16 px minimum | `timeline_keeps_idle_gaps_and_reused_connections`, `waterfall_keeps_short_phases_inside_the_track`, `visual_regression_workspace` |
| Redirections, requêtes sautées et budget de corps/traces | `folder_methods_keep_skipped_entries_and_separate_redirects`, `large_folder_keeps_first_response_and_limits_payload_not_metadata`, `large_bodies_are_loaded_within_the_budget_of_the_run` |
| Dernier run préservé par onglet sans rejeu, suppression à la fermeture, renommage sans perte, duplication sans héritage | `restore_last_run_per_tab_without_replay`, `saved_run_follows_rename_but_not_a_duplicate` |
| Résultat précédent intact après interruption ; rejet des indices invalides, chemins hors dossier et JSON illisible | `restore_last_run_ignores_partial_cancelled_and_invalid_data` |

## Fichiers de variables

| Demande et critère vérifié | Tests automatiques |
|---|---|
| Création, ouverture, renommage, déplacement, retrait sans suppression puis suppression sur disque, conservation des secrets | `manage_external_variable_file_and_preserve_its_secrets` |
| Dossier initial existant, espaces, ancêtre disponible, chemin relatif ; annulation du sélecteur de fichier et duplication des valeurs publiques uniquement | `browse_starts_in_the_nearest_existing_absolute_folder`, `browse_variable_file_can_cancel_then_duplicate_only_public_values` |
| Tableau, crayon Edit au survol, éditeur intégré à droite/en bas, changement de fichier, ligne vide, validation des doublons | `filter_variables_and_reject_duplicate_names`, `visual_regression_workspace` |
| Private limité au dossier physique et ses descendants, Global, sélection persistée et migration | `variable_files_are_scoped_to_each_file_in_a_folder_run`, `migrate_variable_selection_to_physical_folders_and_shared_globals`, `variable_badges_follow_scope_and_open_the_matching_editor` |
| Sélecteur segmenté sans modale, liens `{}` seulement sur les onglets concernés, avertissement d'accolades simples dans Value | `variable_badges_follow_scope_and_open_the_matching_editor` |
| Désélection générale, ordre de priorité, Request → Raw/Variables, portées et valeurs réellement utilisées au lancement | `send_with_variable_files_and_inspect_response`, `variable_files_override_in_selection_order_but_mask_all_secrets`, `request_variables_follow_captures_and_exclude_unused_values` |
| Secrets retirés du fichier public, masquage des échos et captures, protection des résultats enregistrés | `switching_a_variable_to_secret_removes_it_from_the_collection`, `masks_echoed_secrets_and_hides_unfiltered_capture_bodies`, `restore_last_run_per_tab_without_replay` |

Les tests de bout en bout du [runner HTTP](../../hurlui_core/tests/run.rs)
complètent les tests d'interface. Les captures du runner emploient des
rapports synthétiques pour éviter les ports et les durées aléatoires.

## Rendu et limites

Les [références](screenshots/) couvrent l'accueil compact, la palette, le
fichier lié au formulaire, la requête, le runner, la pastille en échec avec
son infobulle, la timeline, la recherche, les préférences, le tableau des
variables, la modale d'ouverture et les éléments absents au démarrage. Les nouvelles vues excluent la barre
d'état et masquent les chemins propres à la machine (tableau et binaire Hurl),
vérifiés séparément. Les petites zones critiques sont aussi contrôlées directement.
Le test refuse une variation d'au moins 0,5 % des pixels avec un écart
supérieur à 24 sur un canal RVB. Examiner les images `actual/` en cas
d'échec avant toute [mise à jour des références](../README.md#régressions-visuelles-sous-linux).

| Couverture partielle | À vérifier sur poste réel |
|---|---|
| Sélecteurs | Dans Create et Move, modifier le dossier avant Browse, vérifier le répertoire réellement affiché par le dialogue natif, annuler et vérifier le texte. Essayer aussi Reveal avec le gestionnaire système. |
| Fenêtres | Déplacer, réduire, maximiser, restaurer et fermer avec les décorations du système, y compris avec plusieurs écrans et mises à l'échelle. Vérifier Windows et macOS séparément de Linux. |
| Mouvements | Le test échantillonne le logo pendant l'aller et le retour, et le fondu sans glissement de la modale Open variable file. Contrôler la fluidité, le sens et les autres modales sur le bureau. |
| Pointeur, aides et styles | Le curseur résolu est testé sur des contrôles représentatifs, pas sur chaque état de chaque composant. Vérifier les menus natifs, les confirmations de fermeture, les infobulles restantes, la couleur ANSI et les autres tailles de fenêtre. |
| Intégration système | Le simulateur GPUI déclenche les scans sans thread système. Les notifications natives sont testées séparément ; vérifier aussi leur intégration avec l'application installée. |

Les variantes abandonnées (Tauri, Wry, thème système, boutons de pliage et
de suppression du contour, onglet History) ne sont pas des fonctionnalités
à réintroduire pour satisfaire un ancien scénario.
