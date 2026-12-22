import 'package:dependencies_module/dependencies_module.dart' hide CoreSetting;
import 'package:flutter/services.dart' show Clipboard, ClipboardData;

import '../../domain/model/core_setting.dart';
import '../controllers/core_settings_controller.dart';
import '../../../../shared/widgets/admin_drawer.dart';

class CoreSettingsPage extends StatefulWidget {
  const CoreSettingsPage({super.key});

  @override
  State<CoreSettingsPage> createState() => _CoreSettingsPageState();
}

class _CoreSettingsPageState extends State<CoreSettingsPage> {
  late final CoreSettingsController _controller;

  @override
  void initState() {
    super.initState();
    _controller = inject<CoreSettingsController>();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _controller.fetchSettings();
    });
  }

  /// P9 — copia o JSON para a área de transferência.
  ///
  /// Área de transferência, e não arquivo: funciona igual no app e no painel
  /// web, sem pedir permissão de disco. Valor cifrado não sai (ver
  /// `exportarJson`).
  Future<void> _exportar() async {
    final messenger = ScaffoldMessenger.of(context);
    await Clipboard.setData(ClipboardData(text: _controller.exportarJson()));
    messenger.showSnackBar(
      const SnackBar(
        content: Text(
          'Configurações copiadas. Os valores cifrados não saem — só a chave.',
        ),
      ),
    );
  }

  /// P9 — cola o JSON exportado de outro ambiente.
  Future<void> _importar() async {
    final messenger = ScaffoldMessenger.of(context);
    final campo = TextEditingController();
    final confirmado = await showDialog<bool>(
      context: context,
      builder: (dialogo) => AlertDialog(
        title: const Text('Importar configurações'),
        content: SizedBox(
          width: 520,
          child: TextField(
            controller: campo,
            maxLines: 14,
            decoration: const InputDecoration(
              hintText: 'Cole aqui o JSON exportado',
              border: OutlineInputBorder(),
            ),
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogo).pop(false),
            child: const Text('Cancelar'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(dialogo).pop(true),
            child: const Text('Importar'),
          ),
        ],
      ),
    );
    if (confirmado != true) return;
    final r = await _controller.importarJson(campo.text);
    messenger.showSnackBar(
      SnackBar(
        content: Text(
          r.erro ??
              '${r.gravadas} gravadas, ${r.puladas} puladas '
                  '(cifradas sem valor não sobrescrevem o destino).',
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return AppScaffold(
      title: 'Configurações Globais',
      drawer: const AdminDrawer(),
      actions: [
        // P9 — o export/import do Django admin da v1: levar a configuração de
        // um ambiente a outro sem redigitar chave por chave.
        IconButton(
          icon: const Icon(Icons.file_upload_outlined),
          tooltip: 'Exportar (copia o JSON)',
          onPressed: _exportar,
        ),
        IconButton(
          icon: const Icon(Icons.file_download_outlined),
          tooltip: 'Importar JSON',
          onPressed: _importar,
        ),
        IconButton(
          icon: const Icon(Icons.refresh),
          tooltip: 'Recarregar',
          onPressed: _controller.fetchSettings,
        ),
      ],
      body: Padding(
        padding: const EdgeInsets.all(24.0),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                Text(
                  'Configurações do Sistema',
                  style: Theme.of(context).textTheme.headlineMedium?.copyWith(
                    fontWeight: FontWeight.bold,
                  ),
                ),
                ElevatedButton.icon(
                  icon: const Icon(Icons.add),
                  label: const Text('Nova Configuração'),
                  onPressed: () => _showEditDialog(context),
                  style: ElevatedButton.styleFrom(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 16,
                      vertical: 12,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 24),
            Expanded(
              child:
                  ViewStateBuilder<CoreSettingsController, List<CoreSetting>>(
                    controller: _controller,
                    onError: (context, error) => AppErrorView(
                      message: error.message,
                      onRetry: _controller.fetchSettings,
                    ),
                    onSuccess: (context, settings) {
                      if (settings.isEmpty) {
                        return const Center(
                          child: Text('Nenhuma configuração cadastrada.'),
                        );
                      }
                      return _buildSettingsList(settings);
                    },
                  ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildSettingsList(List<CoreSetting> settings) {
    final isDark = Theme.of(context).brightness == Brightness.dark;

    return ListView.separated(
      itemCount: settings.length,
      separatorBuilder: (_, _) => const SizedBox(height: 12),
      // O context do item NÃO abre diálogos: ele é desmontado quando a lista
      // recarrega, e o `context.mounted` de depois do await engoliria tanto o
      // fechamento da janela quanto a mensagem de erro.
      itemBuilder: (itemContext, index) {
        final setting = settings[index];
        return AppCard(
          padding: const EdgeInsets.all(16),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Text(
                          setting.key,
                          style: Theme.of(context).textTheme.titleMedium
                              ?.copyWith(
                                fontWeight: FontWeight.bold,
                                color: Theme.of(context).colorScheme.primary,
                              ),
                        ),
                        if (setting.encrypted) ...[
                          const SizedBox(width: 8),
                          Container(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 8,
                              vertical: 2,
                            ),
                            decoration: BoxDecoration(
                              color: context.colors.warning.withValues(
                                alpha: isDark ? 0.2 : 0.1,
                              ),
                              borderRadius: BorderRadius.circular(4),
                              border: Border.all(
                                color: context.colors.warning.withValues(
                                  alpha: 0.5,
                                ),
                              ),
                            ),
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Icon(
                                  Icons.lock,
                                  size: 12,
                                  color: context.colors.warning,
                                ),
                                SizedBox(width: 4),
                                Text(
                                  'Cifrado',
                                  style: TextStyle(
                                    fontSize: 10,
                                    fontWeight: FontWeight.bold,
                                    color: context.colors.warning,
                                  ),
                                ),
                              ],
                            ),
                          ),
                        ],
                      ],
                    ),
                    const SizedBox(height: 4),
                    Text(
                      setting.description.isNotEmpty
                          ? setting.description
                          : 'Sem descrição cadastrada.',
                      style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                        color: Theme.of(context).hintColor,
                      ),
                    ),
                    const SizedBox(height: 8),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 12,
                        vertical: 8,
                      ),
                      decoration: BoxDecoration(
                        color: isDark
                            ? context.colors.fgMuted
                            : context.colors.fgMuted,
                        borderRadius: BorderRadius.circular(6),
                      ),
                      child: Text(
                        setting.value,
                        style: const TextStyle(
                          fontFamily: 'monospace',
                          fontSize: 13,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 16),
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  IconButton(
                    icon: Icon(Icons.edit, color: context.colors.info),
                    tooltip: 'Editar',
                    onPressed: () => _showEditDialog(context, setting),
                  ),
                  IconButton(
                    icon: Icon(Icons.delete, color: context.colors.danger),
                    tooltip: 'Excluir',
                    onPressed: () => _confirmDelete(context, setting.key),
                  ),
                ],
              ),
            ],
          ),
        );
      },
    );
  }

  void _showEditDialog(BuildContext context, [CoreSetting? setting]) {
    final keyController = TextEditingController(text: setting?.key);
    final valController = TextEditingController(text: setting?.value);
    final descController = TextEditingController(text: setting?.description);
    bool encrypted = setting?.encrypted ?? false;
    final isNew = setting == null;

    showDialog(
      context: context,
      builder: (dialogContext) => DialogoComCampos(
        campos: [keyController, valController, descController],
        builder: (dialogContext) {
          return StatefulBuilder(
            builder: (stateContext, setStateDialog) {
              return AlertDialog(
                title: Text(
                  isNew ? 'Nova Configuração Global' : 'Editar Configuração',
                ),
                content: SizedBox(
                  width: 500,
                  child: SingleChildScrollView(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        AppTextField(
                          label: 'Chave (Key)',
                          hint: 'ex: OPENAI_DEFAULT_MODEL',
                          controller: keyController,
                          // Não permite editar a chave de uma config existente
                          keyboardType: TextInputType.text,
                        ),
                        const SizedBox(height: 16),
                        AppTextField(
                          label: 'Valor (Value)',
                          hint: 'Informe o valor',
                          controller: valController,
                          obscureText: encrypted,
                          obscureToggle: encrypted,
                        ),
                        const SizedBox(height: 16),
                        AppTextField(
                          label: 'Descrição',
                          hint:
                              'Explicação sobre a utilidade desta configuração',
                          controller: descController,
                        ),
                        const SizedBox(height: 16),
                        CheckboxListTile(
                          title: const Text(
                            'Criptografar/Cifrar valor no banco',
                          ),
                          subtitle: const Text(
                            'Recomendado para senhas e API Keys',
                          ),
                          value: encrypted,
                          onChanged: isNew
                              ? (val) => setStateDialog(
                                  () => encrypted = val ?? false,
                                )
                              : null, // Não permite alterar criptografia de chave existente
                        ),
                      ],
                    ),
                  ),
                ),
                actions: [
                  TextButton(
                    onPressed: () => Navigator.pop(dialogContext),
                    child: const Text('Cancelar'),
                  ),
                  PrimaryButton(
                    label: 'Salvar',
                    expand: false,
                    onPressed: () async {
                      final key = keyController.text.trim();
                      final value = valController.text.trim();
                      final description = descController.text.trim();

                      if (key.isBlank()) {
                        ScaffoldMessenger.of(context).showSnackBar(
                          const SnackBar(
                            content: Text('A chave não pode ser vazia.'),
                          ),
                        );
                        return;
                      }

                      // Resolvidos ANTES do await: salvar recarrega a lista, e o
                      // context que abriu o diálogo pode já ter sido desmontado
                      // quando a resposta chega.
                      final navigator = Navigator.of(dialogContext);
                      final messenger = ScaffoldMessenger.of(context);

                      final res = await _controller.upsertSetting(
                        key: key,
                        value: value,
                        encrypted: encrypted,
                        description: description,
                      );

                      navigator.pop();
                      messenger.showSnackBar(
                        SnackBar(
                          content: Text(switch (res) {
                            Failure(:final error) =>
                              'Erro ao salvar: ${ErrorMessageMapper.map(error)}',
                            _ => 'Configuração salva com sucesso.',
                          }),
                        ),
                      );
                    },
                  ),
                ],
              );
            },
          );
        },
      ),
    );
  }

  void _confirmDelete(BuildContext context, String key) {
    showDialog(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          title: const Text('Confirmar Exclusão'),
          content: Text('Tem certeza de que deseja excluir a chave "$key"?'),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(dialogContext),
              child: const Text('Cancelar'),
            ),
            ElevatedButton(
              onPressed: () async {
                // Mesmo motivo do diálogo de edição: excluir recarrega a
                // lista e desmonta a linha que abriu esta janela.
                final navigator = Navigator.of(dialogContext);
                final messenger = ScaffoldMessenger.of(context);

                final res = await _controller.deleteSetting(key);
                navigator.pop();
                messenger.showSnackBar(
                  SnackBar(
                    content: Text(switch (res) {
                      Failure(:final error) =>
                        'Erro ao excluir: ${ErrorMessageMapper.map(error)}',
                      _ => 'Configuração excluída com sucesso.',
                    }),
                  ),
                );
              },
              style: ElevatedButton.styleFrom(
                backgroundColor: context.colors.danger,
              ),
              child: Text(
                'Excluir',
                style: TextStyle(color: Theme.of(context).colorScheme.onError),
              ),
            ),
          ],
        );
      },
    );
  }
}

extension on String {
  bool isBlank() => trim().isEmpty;
}
