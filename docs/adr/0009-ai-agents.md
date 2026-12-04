# ADR 0009: Halaman AI Agents

- Status: Diterima
- Tanggal: 2026-12-04

## Keputusan
Satu halaman baca-saja (`digidaw_finder_index::agents`, `digidaw-finder-ui/src/agents_ui.rs`) dengan empat bagian:

| Bagian | Sumber |
|---|---|
| Proyek dengan konfigurasi agent | Walk `~` (kedalaman 5, tanpa `~/Library`, folder tersembunyi, `node_modules`/`target`/`vendor`/`dist`, menghormati `.gitignore`): `CLAUDE.md`, `.claude/`, `.mcp.json`, `AGENTS.md`, `.cursor/`, `.cursorrules`, `.windsurfrules`, `.github/copilot-instructions.md`, `GEMINI.md`, `.codex/`, `.vscode/mcp.json` |
| Server MCP | `~/.claude.json` (global + per proyek), Claude Desktop, `~/.cursor/mcp.json`, Windsurf, VS Code `mcp.json` (kunci `servers`), dan `.mcp.json`/`.cursor/mcp.json`/`.vscode/mcp.json` di proyek yang ditemukan |
| Pemakaian token | Transkrip Claude Code `~/.claude/projects/*/*.jsonl` yang diubah dalam 30 hari: baris `assistant` → `message.usage` (input, output, cache read, cache write), satu kali per `message.id` (satu respons bisa tertulis di beberapa baris); dikelompokkan per `cwd` |
| Server lokal | `/usr/sbin/lsof -nP -iTCP -sTCP:LISTEN -F pcn` lalu `lsof -a -d cwd -p <pids> -F pn` untuk folder kerja; argumen tetap, tanpa shell, batas waktu 5 s. Folder `/` = layanan aplikasi/sistem. Alamat selain loopback ditandai "Any network" |

## Privasi
- Nilai `env` server MCP tidak pernah disimpan; hanya nama variabelnya (biasanya berisi API key).
- Dari transkrip hanya angka pemakaian dan `cwd` yang dibaca; isi percakapan dibuang per baris.
- Tidak ada data yang dikirim ke mana pun.

## Batasan
- Pemakaian token hanya untuk Claude Code (format lokal agent lain belum stabil/terdokumentasi).
- "30 hari" berarti sesi yang file transkripnya diubah dalam 30 hari; sesi panjang yang dimulai lebih awal ikut terhitung seluruhnya.
- Diukur di Mac pengembang: seluruh laporan 0,27 s (release).
