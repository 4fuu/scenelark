class Sclk < Formula
  desc "Run external GDScript against standard Godot projects"
  homepage "https://github.com/4fuu/scenelark"
  license "LicenseRef-MITNC-1.0"
  url "https://github.com/4fuu/scenelark/releases/download/v2026.1222.1/sclk-2026.1222.1-aarch64-apple-darwin.tar.gz"
  version "2026.1222.1"
  sha256 "fa2d40cedbcb18e1da4fdef94357c6927bbeb63bb669ee5926d7c4d1c497e345"

  depends_on arch: :arm64
  depends_on :macos

  def install
    bin.install "sclk"
    prefix.install "LICENSE"
  end

  test do
    assert_equal "sclk #{version}", shell_output("#{bin}/sclk --version").strip
  end
end
