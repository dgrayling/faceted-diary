mod api;
mod time;

use leptos::{prelude::*, task::spawn_local};
use shared::{Column, Note, Post, UpdateColumn};

#[derive(Clone, Copy, PartialEq)]
enum View {
    Board,
    Timeline(i64),
}

#[derive(Clone, Copy, PartialEq)]
enum Auth {
    Checking,
    LoggedOut,
    LoggedIn,
}

/// App-wide reactive state, shared through context.
#[derive(Clone, Copy)]
struct Store {
    columns: RwSignal<Vec<Column>>,
    notes: RwSignal<Vec<Note>>,
    error: RwSignal<Option<String>>,
    view: RwSignal<View>,
    show_archived: RwSignal<bool>,
    auth: RwSignal<Auth>,
}

impl Store {
    fn get() -> Self {
        expect_context()
    }

    fn report<T>(&self, r: api::ApiResult<T>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) if e == api::UNAUTHORIZED => {
                self.auth.set(Auth::LoggedOut);
                None
            }
            Err(e) => {
                self.error.set(Some(e));
                None
            }
        }
    }

    fn reload_columns(self) {
        spawn_local(async move {
            if let Some(cols) = self.report(api::list_columns().await) {
                self.columns.set(cols);
            }
        });
    }

    fn reload_notes(self) {
        spawn_local(async move {
            if let Some(n) = self.report(api::list_notes().await) {
                self.notes.set(n);
            }
        });
    }
}

/// NodeRef for an <input> that grabs focus as soon as it is mounted.
fn autofocus_input() -> NodeRef<leptos::html::Input> {
    let r = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(el) = r.get() {
            let _ = el.focus();
        }
    });
    r
}

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let store = Store {
        columns: RwSignal::new(vec![]),
        notes: RwSignal::new(vec![]),
        error: RwSignal::new(None),
        view: RwSignal::new(View::Board),
        show_archived: RwSignal::new(false),
        auth: RwSignal::new(Auth::Checking),
    };
    provide_context(store);
    spawn_local(async move {
        let ok = api::session().await.is_ok();
        store.auth.set(if ok { Auth::LoggedIn } else { Auth::LoggedOut });
    });
    // Load data whenever we become logged in; clear it when logged out.
    Effect::new(move |_| match store.auth.get() {
        Auth::LoggedIn => {
            store.reload_columns();
            store.reload_notes();
        }
        Auth::LoggedOut => {
            store.columns.set(vec![]);
            store.notes.set(vec![]);
            store.view.set(View::Board);
        }
        Auth::Checking => {}
    });
    let logout = move |_| {
        spawn_local(async move {
            let _ = api::logout().await;
            store.auth.set(Auth::LoggedOut);
        })
    };

    let archived_count =
        move || store.columns.with(|c| c.iter().filter(|c| c.archived).count());

    view! {
        <header class="topbar">
            <h1 on:click=move |_| store.view.set(View::Board)>"Faceted Diary"</h1>
            <div class="topbar-right">
                <Show when=move || store.auth.get() == Auth::LoggedIn>
                    <button class="ghost" on:click=logout>"Log out"</button>
                </Show>
                <Show when=move || { archived_count() > 0 }>
                    <label class="toggle">
                        <input
                            type="checkbox"
                            prop:checked=move || store.show_archived.get()
                            on:change=move |ev| store.show_archived.set(event_target_checked(&ev))
                        />
                        {move || format!("Show archived ({})", archived_count())}
                    </label>
                </Show>
            </div>
        </header>
        <Show when=move || store.error.get().is_some()>
            <div class="toast" on:click=move |_| store.error.set(None)>
                {move || store.error.get().unwrap_or_default()}
                <span class="toast-x">"✕"</span>
            </div>
        </Show>
        {move || match (store.auth.get(), store.view.get()) {
            (Auth::Checking, _) => ().into_any(),
            (Auth::LoggedOut, _) => view! { <Login /> }.into_any(),
            (Auth::LoggedIn, View::Board) => view! { <Board /> }.into_any(),
            (Auth::LoggedIn, View::Timeline(id)) => view! { <Timeline id=id /> }.into_any(),
        }}
    }
}

#[component]
fn Login() -> impl IntoView {
    let store = Store::get();
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let submit = move || {
        let pw = password.get_untracked();
        if pw.is_empty() || busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api::login(pw).await {
                Ok(()) => {
                    password.set(String::new());
                    store.auth.set(Auth::LoggedIn);
                }
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    };
    view! {
        <main class="login-page">
            <form class="login-card" on:submit=move |ev| { ev.prevent_default(); submit(); }>
                <h2>"Welcome back"</h2>
                <p class="meta">"Enter your diary password."</p>
                // lets password managers / iCloud Keychain save the login
                <input type="text" name="username" autocomplete="username" value="diary" hidden />
                <input
                    type="password"
                    name="password"
                    autocomplete="current-password"
                    placeholder="Password"
                    node_ref=autofocus_input()
                    prop:value=move || password.get()
                    on:input=move |ev| password.set(event_target_value(&ev))
                />
                <Show when=move || error.get().is_some()>
                    <p class="login-error">{move || error.get().unwrap_or_default()}</p>
                </Show>
                <button class="primary" type="submit" disabled=move || busy.get() || password.with(|p| p.is_empty())>
                    {move || if busy.get() { "Checking…" } else { "Log in" }}
                </button>
            </form>
        </main>
    }
}

#[component]
fn Board() -> impl IntoView {
    let store = Store::get();
    let visible = move || {
        let show = store.show_archived.get();
        store
            .columns
            .get()
            .into_iter()
            .filter(|c| show || !c.archived)
            .collect::<Vec<_>>()
    };
    view! {
        <main class="board">
            <NotesColumn />
            <For each=visible key=|c| c.id let:col>
                <TopicColumn id=col.id />
            </For>
            <NewTopicColumn />
        </main>
    }
}

// ---------------------------------------------------------------- shared bits

/// Textarea + button. Cmd/Ctrl+Enter submits. Clears itself on submit.
#[component]
fn Composer(
    #[prop(into)] placeholder: String,
    #[prop(into)] button: String,
    on_submit: Callback<String>,
) -> impl IntoView {
    let text = RwSignal::new(String::new());
    let submit = move || {
        let t = text.get_untracked();
        if !t.trim().is_empty() {
            on_submit.run(t);
            text.set(String::new());
        }
    };
    view! {
        <div class="composer">
            <textarea
                rows="3"
                placeholder=placeholder
                prop:value=move || text.get()
                on:input=move |ev| text.set(event_target_value(&ev))
                on:keydown=move |ev| {
                    if ev.key() == "Enter" && (ev.meta_key() || ev.ctrl_key()) {
                        ev.prevent_default();
                        submit();
                    }
                }
            ></textarea>
            <div class="composer-row">
                <span class="hint">"⌘/Ctrl + Enter"</span>
                <button
                    class="primary"
                    disabled=move || text.with(|t| t.trim().is_empty())
                    on:click=move |_| submit()
                >
                    {button}
                </button>
            </div>
        </div>
    }
}

/// One dated entry (post or note) with inline edit and delete.
#[component]
fn Entry(
    body: String,
    #[prop(into)] date_label: String,
    edited: bool,
    on_save: Callback<String>,
    on_delete: Callback<()>,
) -> impl IntoView {
    let editing = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);
    let draft = RwSignal::new(body.clone());
    let body_for_cancel = body.clone();

    view! {
        <article class="entry">
            <div class="entry-head">
                <time>{date_label}</time>
                {edited.then(|| view! { <span class="edited">"edited"</span> })}
                <div class="entry-actions">
                    <button class="ghost" title="Edit" on:click=move |_| editing.set(true)>"Edit"</button>
                    <button class="ghost danger" title="Delete" on:click=move |_| confirm_delete.set(true)>"Delete"</button>
                </div>
            </div>
            <Show when=move || confirm_delete.get()>
                <div class="confirm">
                    "Delete this entry?"
                    <button class="danger-solid" on:click=move |_| on_delete.run(())>"Delete"</button>
                    <button class="ghost" on:click=move |_| confirm_delete.set(false)>"Cancel"</button>
                </div>
            </Show>
            {
                let body = body.clone();
                let body_for_cancel = body_for_cancel.clone();
                move || {
                    if editing.get() {
                        let cancel_body = body_for_cancel.clone();
                        let input = NodeRef::<leptos::html::Textarea>::new();
                        Effect::new(move |_| {
                            if let Some(el) = input.get() {
                                let _ = el.focus();
                            }
                        });
                        view! {
                            <div class="entry-edit">
                                <textarea
                                    node_ref=input
                                    rows="4"
                                    prop:value=move || draft.get()
                                    on:input=move |ev| draft.set(event_target_value(&ev))
                                    on:keydown=move |ev| {
                                        if ev.key() == "Enter" && (ev.meta_key() || ev.ctrl_key()) {
                                            ev.prevent_default();
                                            on_save.run(draft.get_untracked());
                                            editing.set(false);
                                        }
                                    }
                                ></textarea>
                                <div class="composer-row">
                                    <button class="ghost" on:click=move |_| {
                                        draft.set(cancel_body.clone());
                                        editing.set(false);
                                    }>"Cancel"</button>
                                    <button class="primary" on:click=move |_| {
                                        on_save.run(draft.get_untracked());
                                        editing.set(false);
                                    }>"Save"</button>
                                </div>
                            </div>
                        }
                        .into_any()
                    } else {
                        view! { <p class="entry-body">{body.clone()}</p> }.into_any()
                    }
                }
            }
        </article>
    }
}

// ---------------------------------------------------------------- notes

#[component]
fn NotesColumn() -> impl IntoView {
    let store = Store::get();
    let add = Callback::new(move |body: String| {
        spawn_local(async move {
            if store.report(api::create_note(body).await).is_some() {
                store.reload_notes();
            }
        });
    });
    view! {
        <section class="column notes">
            <div class="column-head">
                <h2>"Notes"</h2>
                <span class="meta">"General insights"</span>
            </div>
            <Composer placeholder="An insight, a thought…" button="Add note" on_submit=add />
            <div class="entries">
                <For
                    each=move || store.notes.get()
                    key=|n| (n.id, n.updated_at.clone())
                    let:note
                >
                    {
                        let id = note.id;
                        view! {
                            <Entry
                                body=note.body.clone()
                                date_label=time::full(&note.created_at)
                                edited=note.updated_at != note.created_at
                                on_save=Callback::new(move |b: String| spawn_local(async move {
                                    if store.report(api::update_note(id, b).await).is_some() {
                                        store.reload_notes();
                                    }
                                }))
                                on_delete=Callback::new(move |_| spawn_local(async move {
                                    if store.report(api::delete_note(id).await).is_some() {
                                        store.reload_notes();
                                    }
                                }))
                            />
                        }
                    }
                </For>
                <Show when=move || store.notes.with(|n| n.is_empty())>
                    <p class="empty">"No notes yet."</p>
                </Show>
            </div>
        </section>
    }
}

// ---------------------------------------------------------------- topics

fn load_posts(store: Store, id: i64, posts: RwSignal<Vec<Post>>) {
    spawn_local(async move {
        if let Some(p) = store.report(api::list_posts(id).await) {
            posts.set(p);
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Closed,
    Open,
    Renaming,
    Deleting,
}

#[component]
fn TopicColumn(id: i64) -> impl IntoView {
    let store = Store::get();
    let col = Memo::new(move |_| store.columns.with(|cs| cs.iter().find(|c| c.id == id).cloned()));
    let posts = RwSignal::new(Vec::<Post>::new());
    load_posts(store, id, posts);

    let add = Callback::new(move |body: String| {
        spawn_local(async move {
            if store.report(api::create_post(id, body).await).is_some() {
                load_posts(store, id, posts);
                store.reload_columns();
            }
        });
    });

    let title = move || col.with(|c| c.as_ref().map(|c| c.title.clone()).unwrap_or_default());
    let archived = move || col.with(|c| c.as_ref().is_some_and(|c| c.archived));

    view! {
        <section class="column topic" class:archived=archived>
            <div class="column-head">
                <h2 class="clickable" title="Open timeline" on:click=move |_| store.view.set(View::Timeline(id))>
                    {title}
                </h2>
                <span class="meta">
                    {move || col.with(|c| c.as_ref().map(|c| {
                        let last = c.last_post_at.as_deref().map(|t| format!(" · last {}", time::ago(t))).unwrap_or_default();
                        format!("{} {}{}", c.post_count, if c.post_count == 1 { "entry" } else { "entries" }, last)
                    }).unwrap_or_default())}
                </span>
                <TopicMenu id=id col=col />
            </div>
            <Composer placeholder="What's happening with this?" button="Add" on_submit=add />
            <div class="entries">
                <For each=move || posts.get() key=|p| (p.id, p.updated_at.clone()) let:post>
                    {
                        let pid = post.id;
                        view! {
                            <Entry
                                body=post.body.clone()
                                date_label=time::full(&post.created_at)
                                edited=post.updated_at != post.created_at
                                on_save=Callback::new(move |b: String| spawn_local(async move {
                                    if store.report(api::update_post(pid, b).await).is_some() {
                                        load_posts(store, id, posts);
                                    }
                                }))
                                on_delete=Callback::new(move |_| spawn_local(async move {
                                    if store.report(api::delete_post(pid).await).is_some() {
                                        load_posts(store, id, posts);
                                        store.reload_columns();
                                    }
                                }))
                            />
                        }
                    }
                </For>
                <Show when=move || posts.with(|p| p.is_empty())>
                    <p class="empty">"Nothing here yet. Add the first entry above."</p>
                </Show>
            </div>
        </section>
    }
}

#[component]
fn TopicMenu(id: i64, col: Memo<Option<Column>>) -> impl IntoView {
    let store = Store::get();
    let menu = RwSignal::new(Menu::Closed);
    let rename_text = RwSignal::new(String::new());
    let delete_text = RwSignal::new(String::new());
    let title = move || col.with(|c| c.as_ref().map(|c| c.title.clone()).unwrap_or_default());

    let patch = move |u: UpdateColumn| {
        spawn_local(async move {
            if store.report(api::update_column(id, u).await).is_some() {
                store.reload_columns();
            }
        });
    };

    // Swap position with the neighbouring visible column.
    let shift = move |dir: i64| {
        let show = store.show_archived.get_untracked();
        let cols: Vec<Column> = store
            .columns
            .get_untracked()
            .into_iter()
            .filter(|c| show || !c.archived)
            .collect();
        let Some(i) = cols.iter().position(|c| c.id == id) else { return };
        let j = i as i64 + dir;
        if j < 0 || j >= cols.len() as i64 {
            return;
        }
        let (a, b) = (cols[i].clone(), cols[j as usize].clone());
        spawn_local(async move {
            let r1 = api::update_column(a.id, UpdateColumn { position: Some(b.position), ..Default::default() }).await;
            let r2 = api::update_column(b.id, UpdateColumn { position: Some(a.position), ..Default::default() }).await;
            store.report(r1.and(r2));
            store.reload_columns();
        });
        menu.set(Menu::Closed);
    };

    view! {
        <div class="menu-wrap">
            <button class="ghost icon" title="Topic options" on:click=move |_| {
                menu.update(|m| *m = if *m == Menu::Closed { Menu::Open } else { Menu::Closed })
            }>"⋯"</button>
            {move || match menu.get() {
                Menu::Closed => ().into_any(),
                Menu::Open => view! {
                    <div class="menu">
                        <button on:click=move |_| { rename_text.set(title()); menu.set(Menu::Renaming) }>"Rename"</button>
                        <button on:click=move |_| shift(-1)>"Move left"</button>
                        <button on:click=move |_| shift(1)>"Move right"</button>
                        <button on:click=move |_| {
                            let archived = col.with_untracked(|c| c.as_ref().is_some_and(|c| c.archived));
                            patch(UpdateColumn { archived: Some(!archived), ..Default::default() });
                            menu.set(Menu::Closed);
                        }>
                            {move || if col.with(|c| c.as_ref().is_some_and(|c| c.archived)) { "Unarchive" } else { "Archive" }}
                        </button>
                        <button class="danger" on:click=move |_| { delete_text.set(String::new()); menu.set(Menu::Deleting) }>"Delete…"</button>
                    </div>
                }.into_any(),
                Menu::Renaming => view! {
                    <div class="menu menu-form">
                        <input
                            node_ref=autofocus_input()
                            prop:value=move || rename_text.get()
                            on:input=move |ev| rename_text.set(event_target_value(&ev))
                            on:keydown=move |ev| if ev.key() == "Enter" {
                                patch(UpdateColumn { title: Some(rename_text.get_untracked()), ..Default::default() });
                                menu.set(Menu::Closed);
                            }
                        />
                        <div class="composer-row">
                            <button class="ghost" on:click=move |_| menu.set(Menu::Closed)>"Cancel"</button>
                            <button class="primary" on:click=move |_| {
                                patch(UpdateColumn { title: Some(rename_text.get_untracked()), ..Default::default() });
                                menu.set(Menu::Closed);
                            }>"Rename"</button>
                        </div>
                    </div>
                }.into_any(),
                Menu::Deleting => view! {
                    <div class="menu menu-form">
                        <p>"This permanently deletes the topic and all its entries. Type "<strong>{title}</strong>" to confirm."</p>
                        <input
                            node_ref=autofocus_input()
                            prop:value=move || delete_text.get()
                            on:input=move |ev| delete_text.set(event_target_value(&ev))
                        />
                        <div class="composer-row">
                            <button class="ghost" on:click=move |_| menu.set(Menu::Closed)>"Cancel"</button>
                            <button
                                class="danger-solid"
                                disabled=move || delete_text.get().trim() != title()
                                on:click=move |_| spawn_local(async move {
                                    if store.report(api::delete_column(id).await).is_some() {
                                        store.reload_columns();
                                    }
                                })
                            >"Delete forever"</button>
                        </div>
                    </div>
                }.into_any(),
            }}
        </div>
    }
}

#[component]
fn NewTopicColumn() -> impl IntoView {
    let store = Store::get();
    let text = RwSignal::new(String::new());
    let create = move || {
        let t = text.get_untracked();
        if t.trim().is_empty() {
            return;
        }
        text.set(String::new());
        spawn_local(async move {
            if store.report(api::create_column(t).await).is_some() {
                store.reload_columns();
            }
        });
    };
    view! {
        <section class="column new-topic">
            <h2>"+ New topic"</h2>
            <p class="meta">"Something in your life you want to follow over time."</p>
            <input
                placeholder="e.g. Running, New job, Sleep"
                prop:value=move || text.get()
                on:input=move |ev| text.set(event_target_value(&ev))
                on:keydown=move |ev| if ev.key() == "Enter" { create() }
            />
            <button class="primary" disabled=move || text.with(|t| t.trim().is_empty()) on:click=move |_| create()>
                "Create topic"
            </button>
        </section>
    }
}

// ---------------------------------------------------------------- timeline

#[component]
fn Timeline(id: i64) -> impl IntoView {
    let store = Store::get();
    let col = Memo::new(move |_| store.columns.with(|cs| cs.iter().find(|c| c.id == id).cloned()));
    let posts = RwSignal::new(Vec::<Post>::new());
    load_posts(store, id, posts);

    // Oldest first, grouped by month.
    let groups = Memo::new(move |_| {
        let mut ps = posts.get();
        ps.reverse();
        let mut out: Vec<(String, Vec<(Post, Option<String>)>)> = vec![];
        let mut prev: Option<String> = None;
        for p in ps {
            let month = time::month_heading(&p.created_at);
            let gap = prev.as_deref().map(|e| time::gap(e, &p.created_at));
            prev = Some(p.created_at.clone());
            match out.last_mut() {
                Some((m, items)) if *m == month => items.push((p, gap)),
                _ => out.push((month, vec![(p, gap)])),
            }
        }
        out
    });

    let add = Callback::new(move |body: String| {
        spawn_local(async move {
            if store.report(api::create_post(id, body).await).is_some() {
                load_posts(store, id, posts);
                store.reload_columns();
            }
        });
    });

    let title = move || col.with(|c| c.as_ref().map(|c| c.title.clone()).unwrap_or_default());

    view! {
        <main class="timeline-page">
            <aside class="timeline-side">
                <button class="ghost back" on:click=move |_| store.view.set(View::Board)>"← Board"</button>
                <h2>{title}</h2>
                {move || {
                    let ps = posts.get();
                    let first = ps.last().map(|p| time::full(&p.created_at));
                    let last = ps.first().map(|p| time::full(&p.created_at));
                    let span = match (ps.last(), ps.first()) {
                        (Some(a), Some(b)) if ps.len() > 1 => Some(time::gap(&a.created_at, &b.created_at).replace(" later", "")),
                        _ => None,
                    };
                    view! {
                        <dl class="stats">
                            <dt>"Entries"</dt><dd>{ps.len()}</dd>
                            <dt>"First"</dt><dd>{first.unwrap_or_else(|| "—".into())}</dd>
                            <dt>"Latest"</dt><dd>{last.unwrap_or_else(|| "—".into())}</dd>
                            <dt>"Span"</dt><dd>{span.unwrap_or_else(|| "—".into())}</dd>
                        </dl>
                    }
                }}
                <nav class="months">
                    {move || groups.get().into_iter().map(|(m, items)| {
                        let anchor = format!("#m-{}", m.replace(' ', "-"));
                        view! { <a href=anchor>{m}<span>{items.len()}</span></a> }
                    }).collect_view()}
                </nav>
                <Composer placeholder="Add an entry…" button="Add" on_submit=add />
            </aside>
            <section class="timeline">
                <Show when=move || posts.with(|p| p.is_empty())>
                    <p class="empty">"No entries yet."</p>
                </Show>
                {move || groups.get().into_iter().map(|(month, items)| {
                    let anchor = format!("m-{}", month.replace(' ', "-"));
                    view! {
                        <div class="month" id=anchor>
                            <h3>{month}</h3>
                            {items.into_iter().map(|(p, gap)| {
                                let pid = p.id;
                                view! {
                                    {gap.map(|g| view! { <div class="gap">{g}</div> })}
                                    <div class="tl-item">
                                        <span class="dot"></span>
                                        <Entry
                                            body=p.body.clone()
                                            date_label=time::day_time(&p.created_at)
                                            edited=p.updated_at != p.created_at
                                            on_save=Callback::new(move |b: String| spawn_local(async move {
                                                if store.report(api::update_post(pid, b).await).is_some() {
                                                    load_posts(store, id, posts);
                                                }
                                            }))
                                            on_delete=Callback::new(move |_| spawn_local(async move {
                                                if store.report(api::delete_post(pid).await).is_some() {
                                                    load_posts(store, id, posts);
                                                    store.reload_columns();
                                                }
                                            }))
                                        />
                                    </div>
                                }
                            }).collect_view()}
                        </div>
                    }
                }).collect_view()}
            </section>
        </main>
    }
}
