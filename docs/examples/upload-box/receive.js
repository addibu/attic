// Called for every request received. What it returns is the HTTP response.
attic.background(async (request) => {
  const text = (status, body) => ({ status, headers: { "content-type": "text/plain; charset=utf-8" }, body });
  if (request.method !== "PUT" && request.method !== "POST") return text(405, "Send a file with PUT or POST.\n");
  const name = decodeURIComponent(request.path.split("/").pop());
  if (!name) return text(400, "Add the file name at the end of the address.\n");
  const file = await attic.files.create(name, await request.bytes());
  return text(201, `${file.name} has arrived.\n`);
});
