import java.io.File
import org.apache.tools.ant.taskdefs.condition.Os
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.logging.LogLevel
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.TaskAction
import javax.inject.Inject
import org.gradle.process.ExecOperations

abstract class BuildTask : DefaultTask() {
    @get:Inject
    abstract val execOperations: ExecOperations

    @Input
    var rootDirRel: String? = null
    @Input
    var projectDir: String? = null
    @Input
    var target: String? = null
    @Input
    var release: Boolean? = null

    @TaskAction
    fun assemble() {
        val executable = """npm""";
        try {
            runTauriCli(executable)
        } catch (e: Exception) {
            if (Os.isFamily(Os.FAMILY_WINDOWS)) {
                // Try different Windows-specific extensions
                val fallbacks = listOf(
                    "$executable.exe",
                    "$executable.cmd",
                    "$executable.bat",
                )

                var lastException: Exception = e
                for (fallback in fallbacks) {
                    try {
                        runTauriCli(fallback)
                        return
                    } catch (fallbackException: Exception) {
                        lastException = fallbackException
                    }
                }
                throw lastException
            } else {
                throw e;
            }
        }
    }

    fun runTauriCli(executable: String) {
        val rootDirRel = rootDirRel ?: throw GradleException("rootDirRel cannot be null")
        val target = target ?: throw GradleException("target cannot be null")
        val release = release ?: throw GradleException("release cannot be null")
        val args = listOf("run", "--", "tauri", "android", "android-studio-script");

        execOperations.exec {
            workingDir(File(projectDir, rootDirRel))
            executable(executable)
            args(args)
            if (logger.isEnabled(LogLevel.DEBUG)) {
                args("-vv")
            } else if (logger.isEnabled(LogLevel.INFO)) {
                args("-v")
            }
            if (release) {
                args("--release")
            }
            args(listOf("--target", target))
        }.assertNormalExitValue()
        copySdl(rootDirRel, target, release)
    }

    // ZeroPad: SDL3 is its own shared library on Android (libSDL3.so, built by the sdl3 crate next
    // to the app's library). Put it beside the app's library so MainActivity can load it first.
    private fun copySdl(rootDirRel: String, target: String, release: Boolean) {
        val (triple, abi) = when (target) {
            "aarch64" -> "aarch64-linux-android" to "arm64-v8a"
            "armv7" -> "armv7-linux-androideabi" to "armeabi-v7a"
            "i686" -> "i686-linux-android" to "x86"
            "x86_64" -> "x86_64-linux-android" to "x86_64"
            else -> throw GradleException("unknown target $target")
        }
        val srcTauri = File(projectDir, rootDirRel)
        val workspace = File(srcTauri, "../../..").canonicalFile
        val profile = if (release) "release" else "debug"
        val profileDir = File(workspace, "target/$triple/$profile")
        // Usually copied next to the app's library by the sdl3 crate; when the build was restored
        // from a cache, take it from the sdl3-sys build output instead.
        val sdl = File(profileDir, "libSDL3.so").takeIf { it.exists() }
            ?: File(profileDir, "build").listFiles { f -> f.name.startsWith("sdl3-sys-") }
                ?.map { File(it, "out/lib/libSDL3.so") }?.filter { it.exists() }?.maxByOrNull { it.lastModified() }
            ?: throw GradleException("libSDL3.so not found in $profileDir")
        val dest = File(projectDir, "src/main/jniLibs/$abi/libSDL3.so")
        dest.parentFile.mkdirs()
        sdl.copyTo(dest, overwrite = true)
    }
}