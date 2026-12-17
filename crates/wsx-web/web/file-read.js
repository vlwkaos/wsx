// What the Files page makes of one `api/file` answer (web/files.js). No imports: `node --test` runs it.

// Why a file is not shown as text: the reader is told which case it is (text that is only too long, or
// not text), with `bytes` (web/lib.js) for the size.
export function unshown(read, bytes) {
  const size = bytes(read.size);
  return read.too_long ? `${size} of text, too long to show here (over 1 MiB)` : `${size} · not text, so not shown here`;
}

// The view of an answer. A page (`token`) draws its frame even when the file is over the text limit; only
// its Source says why it cannot show. Any other file the page does not show is a card.
export function settle(file, data, token, bytes) {
  if (token && data.binary) return { file, pageToken: token, sourceError: unshown(data, bytes) };
  return { file, pageToken: token, ...data };
}
