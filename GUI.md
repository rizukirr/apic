# Desktop GUI

`apic-gui` works on the same `.apic` projects and the same JSON files as the CLI. Both are thin layers over the shared `apic-core` crate, so a contract edited in one reads the same in the other.

```bash
apic-gui
```

## Projects

- **Open, New, Import, Export.** With no project open, the welcome screen offers New project, Open project and an Import menu. The project dropdown in the app bar holds New project, Open project, and Import and Export submenus, each with Postman collection and OpenAPI spec, and Import also has Bruno collection.
  - **Open** only accepts a folder that already holds `.apic/config.toml`, and says so in a popup otherwise.
  - **New** sets up `.apic` in a folder and opens it.
  - **Import** reads a Postman collection, an OpenAPI spec (3.0, 3.1 or Swagger 2.0, JSON or YAML) or a Bruno collection into the open project. The Bruno collection entry picks a folder (`.bru` or YAML) instead of a file and also imports its environments. With no project open, it asks for a folder, sets it up as a new project and imports into it.
  - **Export** writes every contract in the open project to a file you choose: a Postman collection, or an OpenAPI 3.0 spec as YAML or JSON by the file's extension. The environment selected for sending fills variable values from its shared file, and its local file is never read. The save dialog opens in the folder above the project, since a `.json` export inside the contracts folder would be read as a contract. The status line shows how many contracts were exported and how many warnings there were. `apic export` on the command line prints the warnings themselves.
- **Remembered.** The last project reopens on the next launch, and so does the last contract or template you had open in each project, as long as that file is still a valid contract inside that project.
- **Theme.** The sun and moon icon on the right of the app bar switches between light and dark, and the choice is saved.

## Contracts

- **Browse.** The sidebar lists every contract as a folder tree with its method badge. The search icon filters the tree, and `+` starts a new request. With no project open, `+` and the Templates section's `+` first ask for a folder, set it up as a project unless it already is one, open it, and then show the dialog. Hover a row for its `⋮` menu, or right-click it: a folder offers New request here and Delete folder, and a contract offers Delete. Templates live in the collapsible Templates section at the top, under the Contracts and Changes switcher, and its list scrolls once it holds more than about six templates.
- **Read and edit.** Selecting a contract shows its name and description, the method and URL, and the Headers, Query and Request sections, with the responses on the right. The pencil enters edit mode, and the disk saves. A dot next to the disk means unsaved edits.
  - Headers, query params and response headers are grid tables. While editing, the trash icon removes a row and typing into the empty last row adds one.
  - Variables in the URL and in values, `$name`, `${name}`, `{{name}}` and `{name}`, are highlighted in the variable colour. With an environment selected, a name it does not define is drawn in the warning colour instead, unless the path-param popup has a value for it.
  - Each body has a JSON / Multipart dropdown while editing, and a request body also offers GraphQL, WebSocket and gRPC. Multipart bodies are a parts table with Text or File parts. A GraphQL body is a query editor, an Operation field for the operation name and a Variables JSON editor with a Pretty button. A WebSocket body is a list of messages, each with a name, a JSON or Text toggle and a content editor, plus a Listen field for how many milliseconds to wait for replies (default 5000). Sending it shows the transcript as a 101 reply. A gRPC body has Proto, Service and Rpc fields, a list of JSON messages and a Timeout field (default 5000 ms). Sending it shows the gRPC status code as the reply status and the reply message as the body. Switching the body type asks first when it would drop what the body holds.
  - Responses are picked from the dropdown on the right, coloured by status class. "+ New example" adds one with a code and a name.
- **Repair.** An invalid contract opens in a raw JSON editor instead. Once the JSON is valid, the GUI switches back to the structured view.
- **Asks before losing work.** Cancel, opening another contract, opening or creating a project, and closing the window all ask what to do with unsaved edits: Save, Discard or Keep editing. Every delete and discard also asks first.

## Sending

The Send button at the right end of the URL bar, or Ctrl+Enter (Cmd+Enter on macOS), sends the open contract as it is on screen, unsaved edits included, and never writes the file. While the request is in flight the button reads Cancel, and Cancel drops the reply. A request gives up after 30 seconds.

The environment dropdown in the app bar, next to the branch dropdown, lists No environment and every environment in `.apic/env`. The choice is remembered per project. Every send reads the environment from disk again, so an edit to `dev.local.toml` applies on the next send. [SENDING.md](SENDING.md) explains environment files.

- A `{name}` path param the environment does not fill opens a popup that asks for its value before sending. The values are kept for the session and prefilled next time.
- A variable the environment does not define is sent as written, and the status line names it.
- The right pane switches between Examples, the documented responses, and Live, the real one. Send switches to Live, which shows the status coloured like the examples, the time and the size, the body under Response and the reply headers under Headers. A JSON body is pretty-printed and highlighted, other text shows as it is, and a binary body shows its size. Only the first 2 MB of a body is shown.

## Git

When the project sits inside a git repository, the app bar shows a branch dropdown and the sidebar can switch from Contracts to Changes. Everything shells out to your own `git`, so hooks, credential helpers and config behave as they do in a terminal. One git command runs at a time. While one runs, Commit, Unstage, Resolve, the branch names and the confirming buttons of the git popups are disabled and say "Waiting for git".

- **Branches.** The dropdown lists local branches. Picking a name checks it out, and "+ New branch" creates one. The ⋮ button beside each branch opens Pull, Merge and Delete. Pull lists remote branches such as `origin/main`, Merge lists the other local branches and then the remote ones, and picking one asks for confirmation. Confirming checks out that branch first when it is not the current one, fetches every remote for a pull, then merges. A checkout git refuses, for example over uncommitted changes, stops there with git's message. A conflicting merge is left for the conflict resolver. Delete asks for confirmation, is disabled on the current branch, and is never forced. Pull and merge are refused while a contract has unsaved edits, and git never waits on a credential prompt. Switching is refused while a contract has unsaved edits, and after a switch the open contract is reloaded from the new branch, or closed if it does not exist there.
- **Changes.** Every changed file appears once with a checkbox, nested by folder, and the commit contains exactly the ticked files. Conflicts and files outside the project have their own groups. Right-click a file or folder to Unstage or Discard changes.
- **Commit.** The Commit section at the bottom of the sidebar holds the message, an Amend checkbox and the Commit button. Amend loads the last message, and amending a commit that is already on its upstream warns and asks first, since it needs a force push.
- **Diffs.** Selecting a file shows its diff inline, the way VS Code does: old and new line numbers, removed lines on a red background, added lines on green, and the changed part of an edited line in a stronger tint. A changed contract opens on its field-level summary, like `name user-login -> login-v2`, since "Show field changes" is on by default. Uncheck it for the line diff. The choice stays while you click other files.
- **Conflicts.** A conflicted file opens inline, the way VS Code shows it: each conflict has Accept Current, Accept Incoming and Accept Both links above its two sides, Current tinted green and Incoming blue. Opening a conflicted contract from the Contracts list takes you to the same resolver under Changes. A decided block shows the text it will keep, with Undo to choose again. Resolve writes the file and stages it once every block is decided. When a git status finds a file newly conflicted, from a Pull or Merge here or from git outside the app, a Merge conflict popup lists every conflicted file. OK closes it, and it comes back only when another file becomes conflicted.
- **Log.** The clock button next to the branch dropdown opens the git log at the bottom of the window, and whether it is open is remembered. It lists one branch's commits, 500 at a time with Load more at the end, each with its graph, branch and tag labels, subject, author and date. Merge commits are dimmed. The toolbar filters by text or hash (`.*` for a regular expression, `Cc` to match case), Branch (local then remote branches, nothing is checked out), User, Date (last 24 hours, 7 days, 30 days or year) and Paths (the contracts folder or a typed path), and Refresh rereads. Clicking a commit lists its changed files on the right, and clicking a file shows that commit's diff of it in the main area, with Show field changes for a contract. Right-click a commit to Copy hash or Revert it. Revert asks first and adds a commit that undoes it. It is not offered for a merge commit or for another branch than the current one, and it is refused while a contract has unsaved edits. A conflicting revert goes to the conflict resolver.

Not included: push, rebase, stash, cherry-pick, reset, aborting a merge or a revert, and checking out remote branches or commits. Those stay in your terminal.
