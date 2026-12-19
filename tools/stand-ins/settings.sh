#!/bin/sh
# Prints settings that use the stand-ins. usage: settings.sh <folder for a profile and the models>
# With STAND_IN=http://127.0.0.1:PORT (anuvox-llm's example api_stand_in), services with a key too.
here=$(cd "$(dirname "$0")" && pwd); mkdir -p "$1/profile" "$1/other"; : > "$1/model"
cat <<END
schema = 1

[asr]
whisper_cli = "$here/whisper"
vad_tool = "$here/vad"
model = "$1/model"
vad_model = "$1/model"

[translation]
profile = "stand-in"

[[claude_profiles]]
name = "stand-in"
config_dir = "$1/profile"
binary = "$here/claude"

[[claude_profiles]]
name = "other"
config_dir = "$1/other"
binary = "$here/claude"

[voice_engines.tone]
program = "$here/voice"
args = ["$1"]

[voices.bn]
engine = "tone"

[voices.en]
engine = "tone"

[online]
ytdlp = "$here/yt-dlp"
keep_current = false

[local_model]
program = "$here/llama-server"
keep_loaded_seconds = 0
END
mkdir -p "$1/models/llm"; : > "$1/models/llm/stand-in.gguf"
if [ -n "${STAND_IN:-}" ]; then cat <<END

[[providers]]
name = "Stand-in"
kind = "openai"
base_url = "$STAND_IN/openai/v1"

[[providers]]
name = "Stand-in Claude"
kind = "anthropic"
base_url = "$STAND_IN/anthropic"
END
fi
