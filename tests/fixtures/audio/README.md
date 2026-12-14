# 音乐回归测试音频

三段音频均为 100% 原创自制正弦波，无游戏采样。使用 FFmpeg
`2022-10-30-git-ed5a438f05-essentials_build-www.gyan.dev` 离线生成，
每段 1.2 秒，44.1 kHz 单声道 Vorbis，质量参数 1。CI 直接读取文件，无需 FFmpeg。

在仓库根目录使用 Git Bash 生成主曲、正权重回退曲和禁止播放的零权重曲：

```bash
for pair in maintheme:440 peace_track:660 zero_weight:880; do
  "/c/Program Files/oopz/ffmpeg.exe" -nostdin -loglevel error -f lavfi \
    -i "sine=frequency=${pair#*:}:duration=1.2" -ac 1 -c:a libvorbis -q:a 1 \
    "tests/fixtures/audio/${pair%:*}.ogg"
done
```
