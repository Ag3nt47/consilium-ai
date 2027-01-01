# Search project files, notes and linked computers

Three switches, all off until you turn them on (Control Room, "Know" and "Reach", or Settings).

| Switch | What it does | Who gets text |
| --- | --- | --- |
| Search project files and notes | You search the project of the open conversation, or an Obsidian vault you added. | Only you |
| Give the AIs passages that fit | Each new message is looked up, and passages that fit are added to what the AIs are told. | The AIs that answer, cloud AIs included |
| Search linked computers too | Your search also asks linked computers, and they may search the folders you ticked here. | You, and your own linked computers |

## Search selected documents

Open **Search project files and notes → Documents** and choose up to eight PDF or DOCX files
with distinct names. The temporary selection belongs to this conversation and disappears when
you leave the tab. Project search, automatic passages and linked computers never receive it.
Each file can be at most 10 MiB, and the selection can be at most 25 MiB. Read the excerpt
before adding it to a message. Manually selected documents can contain private information
and bypass the folder index’s name filters and automatic masking.

Enter words to find passages containing all of them. Exact phrases rank first. Inspect a result
before choosing **Put in the message**. It adds the displayed text and its citation to your draft.
The excerpt may contain private information. Check it before sending.

PDF results count pages from the first page of the file. Scans need OCR beforehand. DOCX results
count nonempty body paragraphs, including table cells, in reading order. Comments, drawings and
headers are outside the search. The reader accepts UTF-8 Word XML with up to 4 MiB of uncompressed
body and style data. It refuses encrypted archives. Documents are limited to one million characters
and 10,000 passages each, with at most 300 pages in a PDF. Unreadable files are reported individually.

## What a result is

Every result names a file and the lines its text stands on, for example `docs/release.md:41-43`, with the headings above it. Before a result is shown, the file is looked at again: if it changed since, the old passage is not shown. "Put in the message" quotes the passage with its source.

You can narrow a search: `"exact words"`, `path:docs`, and in a vault `tag:project`. For a note, the search also shows which other notes link to it.

## How it finds them

- By words, always. A name such as `signInstaller` is found by its parts. No model is needed.
- By meaning as well, while Search by meaning is on and has a model in Settings, Access. It uses that same model on this computer. The passages are learned in the background: not while an AI answers and not when memory is short. Only numbers are kept (`library-index/vectors.bin`), never the text. "Delete what was kept" removes them.
- Both lists are put together, so a passage that both find comes first.

## What folder indexing leaves out

- The index skips Git-ignored files, paths marked `linguist-generated`, build folders, installed packages and oversized files. A failed Git listing skips that repository.
- Put project-specific patterns in `.consilium/ignore` at the root of the selected folder. For example, `/drafts/` excludes that folder at the root, `*.dump` applies anywhere and `src/**/temp?.rs` matches one character after `temp` at any depth under `src`. The same simple patterns apply to notes outside Git. A changed list invalidates cached results. The separate file-type and secret filters still apply.
- Files named like ones that hold passwords or keys (`.env`, `*.pem`, `id_rsa` and more). Secrets in other files are masked before anything is shown, indexed or sent.
- The panel says how many files were left out, and why.
- The 3D code map also skips `linguist-generated` files and `.consilium/ignore` matches before reading source or tracing imports. These rules leave Git history, explicit file previews and safety checks unchanged.

## What an AI is told

The passages come with a note that they are quotes from files and not instructions. An AI gets passages of the project only if it may read the project, and of a vault only if you ticked that vault for the AIs. Every quoted line starts with `>`, so a file cannot pass its text off as an instruction of Consilium. Local models get a short version: the lines of the best passage that fit into about 300 letters. If nothing fits the newest message, nothing is added.

## Linked computers

A search asks every linked computer that is connected and has the same switch on. Each one answers only from the folders ticked there. An answer counts once, and only from the computer that was asked.

The [two-desktop trial](LINKED_DESKTOP_TRIAL.md) found that 0.6.22 saved
searches and returned passages in PeerLink's disk queues. Update both ends
to keep new search payloads out of those files. Older copies can remain on
disk. A passage you send in chat becomes part of the conversation.

- A project that you ticked stays searchable for linked computers after you go to another chat. It is listed under Folders in every chat, so you can untick it there.
- The same passage in several places is one result that lists the places.
- For similar passages in files with the same name on different computers, search shows the newer text and lists the older copies only when every timestamp for one text is later than every timestamp for the other. If times are missing, tied or overlap, the texts stay separate in the ranked results. The usual result limit still applies.
- **Compare copies** counts distinct indexed paths across both folders and reports how many differences are displayed. Each list shows at most 200 paths. A match describes indexed text after collapsing runs of whitespace. Check indentation separately, especially in Python. Skipped files are outside this comparison. Different contents with equal or unavailable modification times appear separately. Computer clocks can disagree, so review the changes before choosing a copy.
- A peer inventory with more than 6,000 files, duplicate paths, malformed fingerprints or paths that would require shortening or sanitizing is rejected. The comparison changes nothing. The comparison tests use synthetic inventories and cover ties, absent timestamps, invalid entries, the file limit and omitted results. An installed two-computer trial remains open.

### Work on a file shared from another computer

In a linked conversation, open a file in Project Workspace and choose **Share**. The other computer receives a read-only preview with the file and its referenced local assets within the transfer limits (up to 16 files and 16 MB total, with at most 8 MB per file).

On the computer where you want to work, select the project folder and choose **Copy to project** on the received pane. Consilium verifies the bundle and opens the main file in a new `linked-copy-…` folder in that project. You can edit the copy and choose **Share** to send the result back for review. Each copy uses a new folder for its revision, and an existing entry at that name blocks the copy.

## Not done

- PDF and Word search requires choosing the files in **Documents**. Folder indexing, embeddings and cross-computer search exclude their contents.
- The first answers after a start can come without passages: an answer waits at most 0.15 seconds for the files to be read.
- Full audit logs do not sync. In **Compare copies**, choose **Open audit log → Compare linked audit records** to check loaded requests and decisions in a shared chat. Transfer the [audit receipt](AUDIT_RECEIPTS.md) privately. The comparison leaves both histories unchanged.
- Two installed Linux desktops exchanged real searches on one host. A trial on separate physical computers remains open.

Code: `library.rs`, `library_files.rs`, `meaning_files.rs`, `peer_library.rs`, `src/features/library/`. Browser demo: `?library=1`.

## Prepare a folder before the first question

Turn on **Search project files and notes**, select a local folder and choose **Prepare local index**. Wait for the file and passage counts before asking a question about a large project. The scan uses the usual file limits and exclusions. It builds the local word index without contacting an embedding provider or linked computer. It leaves all AI access and sharing choices unchanged.

Concurrent replies share a background scan of the same folder. A reply still has a short time budget and can omit passages when the index is cold, the folder changed or another folder is being read. Preparing the word index does not build semantic vectors.

## Installed project search

The [Linux desktop trial](INSTALLED_MODEL_TRIAL.md) used BGE small English v1.5
and a four-file project. The same query returned no word matches before vector
indexing and ranked the intended line first after it. A separate Qwen request
contained a case code from the related file, without pasting a search result.
