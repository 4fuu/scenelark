class Sclk < Formula
  desc "Run external GDScript against standard Godot projects"
  homepage "https://github.com/4fuu/scenelark"
  license "LicenseRef-MITNC-1.0"
  url "https://github.com/4fuu/scenelark/releases/download/v2026.1222.0/sclk-2026.1222.0-aarch64-apple-darwin.tar.gz"
  version "2026.1222.0"
  sha256 "12fd2a25bc898f3d3a6c3fd092cc188e279973e93d000a1a887690241891ec0f"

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
