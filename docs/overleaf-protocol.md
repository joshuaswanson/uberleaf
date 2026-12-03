# Overleaf real-time protocol

Sources read: Overleaf-Workshop @835a488 (`OW`), overleaf/overleaf @e039ad2 (`OL`). Handshake and cookies confirmed live against overleaf.com, 2026-12-03.

## Auth and HTTP

- Session cookie `overleaf_session2` (self-hosted: `sharelatex.sid`), pasted by the user. Password login hits a captcha.
- Also send the `GCLB` load-balancer cookie, obtained from the first `Set-Cookie` of `GET /socket.io/socket.io.js`. The socket `sid` only exists on one backend.
- CSRF token: `<meta name="ol-csrfToken" content="...">` in `GET /project`; the same page has `ol-user_id`. POSTs send it as `_csrf` in the body and/or `X-Csrf-Token`.
- All requests go from Rust with `Origin: https://www.overleaf.com` (or none). A `tauri://localhost` origin gets a 403.

| Purpose | Request | Notes |
|---|---|---|
| Project list | `GET /user/projects` | `{projects:[{_id,name,accessLevel}]}` |
| Project list (filtered) | `POST /api/project` `{_csrf, filters?, sort?, page?}` | 30/min |
| Entities | `GET /project/:id/entities` | `[{path, type:"doc"\|"file"}]` |
| Binary file | `GET /project/:id/file/:fileId` | may arrive as 206 chunks |
| Binary by hash | `GET /project/:id/blob/:hash` | |
| Doc text | `GET /Project/:id/doc/:docId/download` | |
| Zip | `GET /Project/:id/download/zip` | 10/min per project |
| New doc | `POST /project/:id/doc` `{parent_folder_id,name}` | |
| Upload | `POST /project/:id/upload?folder_id=` multipart | |
| New folder | `POST /project/:id/folder` | |
| Delete | `DELETE /project/:id/{doc\|file\|folder}/:eid` | |

## Socket

socket.io 0.9.

1. `GET /socket.io/1/?t=<ms>&projectId=<id>` returns `<sid>:60:60:websocket,xhr-polling`.
2. `wss://www.overleaf.com/socket.io/1/websocket/<sid>?projectId=<id>` with the same `Cookie` and `Origin`.

Framing: `1::` connect, `2::` heartbeat (echo it), `5:::{"name","args"}` event, `5:<n>+::{...}` event expecting ack, `6:::<n>+[err,...]` ack, `0::` disconnect.

Joining happens at connect time. The server pushes `joinProjectResponse {publicId, project, permissionsLevel, protocolVersion:2}`. Failure: `connectionRejected {message, code?}`, then disconnect. Do not send `joinProject`.

Project tree: `project.rootFolder[0]` is `Folder {_id, name, folders, docs:[{_id,name}], fileRefs:[{_id,name,hash,created,linkedFileData}]}`. Also `rootDoc_id`, `owner`, `members`, `compiler`.

**The server validates every payload with strict schemas; any unknown key disconnects the client.**

## Docs

- `joinDoc(docId, [fromVersion], {encodeRanges:true}, cb)` returns `cb(err, lines, version, ops, ranges, type, {canSkipLeaveDoc})`. Omit `supportsHistoryOT` so docs come back as `sharejs-text-ot`.
- `lines` arrive as UTF-8 bytes packed into latin1 code units. Decode with `decodeURIComponent(escape(s))`.
- `fromVersion` returns the missed ops in `ops`.
- `leaveDoc` is a server no-op; skip it when `canSkipLeaveDoc`.

## Edits

`applyOtUpdate(docId, {doc, v, op:[{p,i}|{p,d}], hash?, lastV?, dupIfSource?}, cb)`

- Op strings are plain Unicode. `p` counts UTF-16 code units. `v` is the base version. An empty `op` is rejected.
- `cb()` means queued. The real ack is `otUpdateApplied {doc, v}` with no `op`, sent to the sender only. Local version becomes `v + 1`.
- Remote: `otUpdateApplied {doc, op, v, meta:{source, user_id, ts, type?}}` for **every doc in the project**, so filter by `doc`. Apply when `msg.v == localVersion` after transforming against inflight and pending ops. Drop it when `msg.v < version`. When `msg.v > version`, we are out of sync: rejoin.
- One op in flight per doc. With no ack after 5s, resend with the same `v` and `dupIfSource:[publicIds that sent it]`.
- `hash` is optional: `sha1("blob " + len + "\0" + text)` of the post-op text.
- The server transforms ops up to 80 versions old. Errors arrive as `otUpdateError(msg, {project_id, doc_id, error})`, followed by a disconnect. Recover by reconnecting and rejoining.
- Docs are capped at 2 MB.

## Cursors

- Send `clientTracking.updatePosition({row, column, doc_id})` (0-based), debounced about 500 ms.
- Receive `clientTracking.clientUpdated({row, column, doc_id, id, user_id, email, name})`. Our own updates echo back, so filter `id != publicId`.
- `clientTracking.clientDisconnected(publicId)`.
- `clientTracking.getConnectedUsers(cb)` returns `[{client_id, first_name, last_name, email, user_id, cursorData?}]`; the reply is delayed about 1s.

## File tree events (spelling is the server's)

`reciveNewDoc(folderId, doc, source, userId)`, `reciveNewFile(folderId, file, source, linkedFileData, userId)`, `reciveNewFolder(folderId, folder, userId)`, `reciveEntityRename(id, name)`, `reciveEntityMove(id, folderId)`, `removeEntity(id, source)`, `rootDocUpdated(id)`, `projectNameUpdated(name)`.

## Connection lifecycle

- Heartbeat timeout 60s.
- Server control events: `reconnectGracefully`, `forceDisconnect(msg, delaySec)`.
- On reconnect: new handshake, new `publicId`, rejoin docs with `fromVersion`, refetch users. Fully close the old socket first.
- Join limit: 45/min per user and project. Wait 15s after `rate-limit hit when joining project`.
