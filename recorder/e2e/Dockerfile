FROM python:3.12-slim
RUN pip install --no-cache-dir livekit livekit-api numpy && apt-get update && apt-get install -y --no-install-recommends ffmpeg procps && rm -rf /var/lib/apt/lists/*
