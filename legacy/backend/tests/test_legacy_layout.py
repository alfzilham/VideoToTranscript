"""The relocated legacy backend must keep using the repository's downloads/ folder."""
from pathlib import Path


def test_default_download_dir_is_repo_root_downloads(monkeypatch):
    monkeypatch.delenv("VTT_DOWNLOAD_DIR", raising=False)
    import importlib
    from backend.downloader import storage

    storage = importlib.reload(storage)
    repo_root = Path(__file__).resolve().parents[3]
    assert storage.ROOT == repo_root / "downloads"
