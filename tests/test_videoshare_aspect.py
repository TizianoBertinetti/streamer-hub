from videoshare import VERTICAL_ASPECT, VideoShareManager, video_aspect


def test_aspect_del_video():
    assert video_aspect(576, 1024) == 0.5625
    assert video_aspect(720, 900) == 0.8
    assert video_aspect(None, 1024) is None
    assert video_aspect(10, 0) is None
    assert video_aspect(1, 100) is None


def test_aspect_desde_el_oembed_de_tiktok():
    meta = VideoShareManager._parse_meta("tiktok", '{"title": "t", "thumbnail_width": 720, "thumbnail_height": 900}')
    assert meta["aspect"] == 0.8
    assert "aspect" not in VideoShareManager._parse_meta("tiktok", '{"title": "t"}')
    assert VERTICAL_ASPECT == 0.5625
