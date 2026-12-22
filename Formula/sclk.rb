class Sclk < Formula
  desc "Run external GDScript against standard Godot projects"
  homepage "https://github.com/4fuu/scenelark"
  license "LicenseRef-MITNC-1.0"
  url "https://github.com/4fuu/scenelark/releases/download/v2026.1222.2/sclk-2026.1222.2-aarch64-apple-darwin.tar.gz"
  version "2026.1222.2"
  sha256 "ffb9ae36f636e8825fdccd4b070ed55735de535bb4583b4fcbaa25afb66769e6"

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
