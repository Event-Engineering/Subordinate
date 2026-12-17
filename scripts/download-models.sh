#!/usr/bin/env bash
# Downloads and verifies the Subordinate speech models (SHA-256 pinned). macOS/Linux.
#   ./download-models.sh                  all models into ./models beside the app
#   ./download-models.sh --dest DIR       custom folder
#   ./download-models.sh --engines nemotron,parakeet
#   ./download-models.sh --verify-only    re-check files already on disk
set -uo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
[[ "$(basename "$here")" == "scripts" ]] && here="$(dirname "$here")"
dest="$here/models"
engines="nemotron moonshine parakeet"
verify_only=0
force=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --dest) dest="$2"; shift 2 ;;
    --engines) engines="${2//,/ }"; shift 2 ;;
    --verify-only) verify_only=1; shift ;;
    --force) force=1; shift ;;
    -h|--help) sed -n '2,6p' "$0"; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done
mkdir -p "$dest"
echo "Model folder: $dest"

# Nemotron Speech Streaming EN 0.6B, ONNX INT4 (pinned Hugging Face commit)
nemo_base="https://huggingface.co/Garnet-Owl/nemo-voice-typing-asr/resolve/c5d3f9b11ddaf05ccd4b93e376a4f3fe1d414a39"
nemo_dir="nemotron-speech-streaming-en-0.6b-int4"
nemo_files="
encoder.onnx 89b7a08b5b1837bc1c8b3019ae0bc361cdce7250453b2daca6591473c8dd52b4
encoder.onnx.data 1a7060f5bf919f3f76a48a0269b5134e2ce194e625206f238c4d4ed453093d0b
decoder.onnx 3bbf05aa83ef9942a24d15fb7bc395b55fa369b2aea2883ca71f457b77df7a9b
decoder.onnx.data cdeaea6b84d05747168ebc6fae03a58a7b66ebd65e3959f70c8df5bfd18276c0
joint.onnx 4d78d3a0affc978c698e4bb04440e80f35f878e7ed957390c8c148315e31072d
joint.onnx.data a9c4504f7cce1935de59de7a8dfff87e7a710c37871286de6a978ff424f1f88f
vocab.txt fbbb3ac65aebb9f0be6020f46f3e4d0ef326b85d852d7ab92db263798b27be34
genai_config.json 05a7eb7cb0d9e1c0858c0624bf248beb3d1dfa1cef6d9a6effc01b479724423c
LICENSE a6f5b307e3ff1acc20fa2fca4ff20fa19c2e2e605fa1f2993e434683803eb61f
"
vad_sha="a4a068cd6cf1ea8355b84327595838ca748ec29a25bc91fc82e6c299ccdc5808"

# Moonshine Streaming Medium (English), ORT format
moon_url="https://blob.handy.computer/moonshine-medium-streaming-en.tar.gz"
moon_tar_sha="07a66f3bff1c77e75a2f637e5a263928a08baae3c29c4c053fc968a9a9373d13"
moon_dir="moonshine-medium-streaming-en"
moon_files="
frontend.ort 378fe8a5d7090a1b9ab88bbb1fc95bde010cdd64ec23419350d2d23c675636e9
encoder.ort a5f11167a62eef61787fe8410453257d6ddb8eba90af461a9604e5f2e93d5322
adapter.ort 16307442b7f4229f2f1511fc51b545cec9616e55872c588f3a297bbc6f4762ea
cross_kv.ort 354b9a955caeb768b528f447f0a36ce4b850ca7b4531900165df304d97904fba
decoder_kv.ort fa67aa87521247f5bf44d3e44d4e4978e58c1f114249c3c6909c882624056715
streaming_config.json 28e83b7a28e91472692a035e0dae3116422ae43aeb2bef5ed822c44ce89b88af
tokenizer.bin 6884b35fd6377d4c4d32336a0bc152f36b64d1e45b6503683cdc238250a8472d
"

# Parakeet TDT 0.6B v2 (English), int8 ONNX: second pass (pinned Hugging Face commit)
pk_base="https://huggingface.co/istupakov/parakeet-tdt-0.6b-v2-onnx/resolve/41d4fb3bd557d47b9d48e0af8160f2fe7d3c05b9"
pk_dir="parakeet-tdt-0.6b-v2-int8"
pk_files="
config.json eaab520009b972fb278a2ecdadb80661031aac7d14cda8b23b6a89eefe1ddd1c
vocab.txt ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d
nemo128.onnx 52a876971ab68a567d3654ae5790234601146ca2808381204e00fdc5b99a3c07
decoder_joint-model.int8.onnx 17de74bc12c87e81556d22d811a836cdab8ff271ea4aedb66c8122422e692804
encoder-model.int8.onnx cae99be49f7c3534ca5325aa268a824cea7892041683d52e2827d6797b1da93f
"

failures=()

sha_ok() { # path expected
  [[ -f "$1" ]] || return 1
  local h
  if command -v shasum >/dev/null; then h=$(shasum -a 256 "$1" | cut -d' ' -f1); else h=$(sha256sum "$1" | cut -d' ' -f1); fi
  [[ "$h" == "$2" ]]
}

ensure_file() { # url path sha
  local name; name=$(basename "$2")
  if [[ $force -eq 0 ]] && sha_ok "$2" "$3"; then echo "  OK      $name"; return; fi
  if [[ $verify_only -eq 1 ]]; then echo "  MISSING/BAD $name"; failures+=("$2"); return; fi
  echo "  GET     $name"
  for i in 1 2 3; do
    # resumable, retries on flaky networks
    if curl -L --fail --retry 5 --retry-delay 3 -C - -o "$2.part" "$1"; then
      mv -f "$2.part" "$2"
      if sha_ok "$2" "$3"; then echo "  OK      $name"; return; fi
      echo "  checksum mismatch for $name (attempt $i)" >&2
      rm -f "$2"
    else
      echo "  download error for $name (attempt $i)" >&2
    fi
  done
  echo "  FAILED  $name"; failures+=("$2")
}

if [[ " $engines " == *" nemotron "* ]]; then
  echo; echo "Nemotron Speech Streaming 0.6B (int4, ~730 MB)"
  mkdir -p "$dest/$nemo_dir"
  while read -r f sha; do
    [[ -n "$f" ]] && ensure_file "$nemo_base/$f" "$dest/$nemo_dir/$f" "$sha"
  done <<< "$nemo_files"
fi

echo; echo "Silero VAD"
ensure_file "$nemo_base/silero_vad.onnx" "$dest/silero_vad.onnx" "$vad_sha"

if [[ " $engines " == *" moonshine "* ]]; then
  echo; echo "Moonshine Streaming Medium (~200 MB)"
  d="$dest/$moon_dir"
  all_ok=1
  while read -r f sha; do [[ -n "$f" ]] && ! sha_ok "$d/$f" "$sha" && all_ok=0; done <<< "$moon_files"
  if [[ $all_ok -eq 1 && $force -eq 0 ]]; then
    while read -r f sha; do [[ -n "$f" ]] && echo "  OK      $f"; done <<< "$moon_files"
  elif [[ $verify_only -eq 1 ]]; then
    echo "  MISSING/BAD moonshine files"; failures+=("$d")
  else
    tarball="$dest/moonshine-medium-streaming-en.tar.gz"
    ensure_file "$moon_url" "$tarball" "$moon_tar_sha"
    if sha_ok "$tarball" "$moon_tar_sha"; then
      tar -xzf "$tarball" -C "$dest" || { echo "tar extraction failed" >&2; exit 1; }
      while read -r f sha; do
        [[ -z "$f" ]] && continue
        if sha_ok "$d/$f" "$sha"; then echo "  OK      $f"; else echo "  BAD     $f"; failures+=("$d/$f"); fi
      done <<< "$moon_files"
      rm -f "$tarball"
    fi
  fi
fi

if [[ " $engines " == *" parakeet "* ]]; then
  echo; echo "Parakeet TDT 0.6B v2 second pass (int8, ~650 MB)"
  mkdir -p "$dest/$pk_dir"
  while read -r f sha; do
    [[ -n "$f" ]] && ensure_file "$pk_base/$f" "$dest/$pk_dir/$f" "$sha"
  done <<< "$pk_files"
fi

echo
if [[ ${#failures[@]} -gt 0 ]]; then
  echo "FAILED: ${#failures[@]} item(s):"; printf '  %s\n' "${failures[@]}"
  exit 1
fi
echo "All model files present and verified."
