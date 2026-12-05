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

    /** Resolve the Node executable without pinning a developer machine path. */
    private fun nodeExecutable(): String {
        val fromEnv = System.getenv("NODE")
        if (!fromEnv.isNullOrBlank()) {
            return fromEnv
        }
        return if (Os.isFamily(Os.FAMILY_WINDOWS)) "node.exe" else "node"
    }

    @TaskAction
    fun assemble() {
        // Gradle's ExecOperations resolves the command through PATH; no
        // extension guessing or absolute machine-specific path is needed.
        // Pass an explicit path to the CLI entrypoint: `node tauri ...` would
        // resolve `tauri` relative to the working directory and break in CI
        // where src-tauri/tauri is not present.
        val projectDirPath = projectDir ?: throw GradleException("projectDir cannot be null")
        val rootDir = File(projectDirPath, rootDirRel ?: throw GradleException("rootDirRel cannot be null"))
        val cliScript = File(rootDir, "../node_modules/@tauri-apps/cli/tauri.js").canonicalFile
        if (!cliScript.isFile) {
            throw GradleException("Tauri CLI not found at ${cliScript.path}; run pnpm install")
        }
        runTauriCli(nodeExecutable(), cliScript.path)
    }

    fun runTauriCli(executable: String, cliScript: String) {
        val rootDirRel = rootDirRel ?: throw GradleException("rootDirRel cannot be null")
        val target = target ?: throw GradleException("target cannot be null")
        val release = release ?: throw GradleException("release cannot be null")
        val args = listOf(cliScript, "android", "android-studio-script");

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
    }
}