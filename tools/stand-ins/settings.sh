#!/bin/sh
# Prints settings that use the stand-ins. usage: settings.sh <folder for a profile and the models>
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
END
