import 'dart:async';

import 'package:design_system_module/design_system_module.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../../domain/model/encaminhamento.dart';
import '../../domain/model/mensagem_thread.dart';
import '../../domain/model/midia_mensagem.dart';
import '../controllers/encaminhamento_controller.dart';
import 'avatar_do_contato.dart';

/// Escolhe até 5 atendimentos em aberto e encaminha a mídia de [mensagem].
///
/// O [controller] é de quem chama, que também o fecha. Devolve `true` quando
/// todos os destinos foram aceitos e `null` quando a pessoa fechou antes.
Future<bool?> mostrarDialogoEncaminharMidia(
  BuildContext context, {
  required MensagemThread mensagem,
  required EncaminhamentoController controller,
}) => showDialog<bool>(
  context: context,
  builder: (_) => _Dialogo(mensagem: mensagem, controller: controller),
);

class _Dialogo extends StatefulWidget {
  final MensagemThread mensagem;
  final EncaminhamentoController controller;

  const _Dialogo({required this.mensagem, required this.controller});

  @override
  State<_Dialogo> createState() => _DialogoState();
}

class _DialogoState extends State<_Dialogo> {
  final _busca = TextEditingController();
  late final TextEditingController _legenda;

  EncaminhamentoController get _controller => widget.controller;
  MidiaMensagem get _midia => widget.mensagem.midia!;

  @override
  void initState() {
    super.initState();
    // Só o texto de um atendente é reaproveitado: o que um cliente escreveu não
    // pode ir a outro sem alguém decidir.
    _legenda = TextEditingController(
      text: widget.mensagem.remetente == 'atendente'
          ? widget.mensagem.legenda
          : '',
    );
    unawaited(_controller.carregar());
  }

  @override
  void dispose() {
    _busca.dispose();
    _legenda.dispose();
    super.dispose();
  }

  void _enviar() => unawaited(
    _controller.encaminhar(_midia.tipo == TipoMidia.audio ? '' : _legenda.text),
  );

  @override
  Widget build(BuildContext context) {
    return BlocConsumer<EncaminhamentoController, EncaminhamentoEstado>(
      bloc: _controller,
      listenWhen: (antes, agora) => !antes.concluido && agora.concluido,
      listener: (context, _) => Navigator.of(context).pop(true),
      builder: (context, estado) {
        final parcial = estado.recusados.isNotEmpty;
        return PopScope(
          // Fechar no meio esconderia o resultado do envio.
          canPop: !estado.enviando,
          child: AlertDialog(
            title: const Text('Encaminhar mídia'),
            content: SizedBox(
              width: 480,
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _Previa(midia: _midia),
                    const SizedBox(height: AppSpacing.md),
                    if (estado.erroDoEnvio case final erro?) ...[
                      _Aviso(texto: erro, erro: true),
                      const SizedBox(height: AppSpacing.md),
                    ],
                    if (parcial) ..._recusados(estado) else ..._escolha(estado),
                    if (widget.mensagem.enviadaPeloContato) ...[
                      const SizedBox(height: AppSpacing.sm),
                      const _Aviso(
                        texto:
                            'Este arquivo foi enviado por um cliente. '
                            'Confirme se pode ser compartilhado.',
                      ),
                    ],
                  ],
                ),
              ),
            ),
            actions: [
              TextButton(
                onPressed: estado.enviando
                    ? null
                    : () => Navigator.of(context).pop(),
                child: Text(parcial ? 'Fechar' : 'Cancelar'),
              ),
              PrimaryButton(
                label: parcial || estado.erroDoEnvio != null
                    ? 'Tentar de novo'
                    : _rotuloDoEnvio(estado.marcados.length),
                expand: false,
                isLoading: estado.enviando,
                onPressed: estado.podeEnviar ? _enviar : null,
              ),
            ],
          ),
        );
      },
    );
  }

  static String _rotuloDoEnvio(int quantos) => switch (quantos) {
    0 => 'Encaminhar',
    1 => 'Encaminhar para 1 atendimento',
    _ => 'Encaminhar para $quantos atendimentos',
  };

  List<Widget> _escolha(EncaminhamentoEstado estado) => [
    if (estado.marcados.isNotEmpty) ...[
      Wrap(
        spacing: AppSpacing.xs,
        runSpacing: AppSpacing.xs,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          for (final destino in estado.marcados)
            InputChip(
              key: ValueKey('marcado-${destino.atendimentoId}'),
              label: Text(destino.nomeParaExibir),
              deleteButtonTooltipMessage: 'Remover',
              onDeleted: estado.enviando
                  ? null
                  : () => _controller.alternar(destino),
            ),
          Text(
            '${estado.marcados.length} de $maximoDeDestinos',
            style: Theme.of(context).textTheme.labelMedium,
          ),
        ],
      ),
      const SizedBox(height: AppSpacing.sm),
    ],
    AppTextField(
      label: 'Buscar por nome ou número',
      controller: _busca,
      prefixIcon: Icons.search,
      onChanged: _controller.buscar,
    ),
    SizedBox(
      height: 2,
      child: estado.buscando ? const LinearProgressIndicator() : null,
    ),
    if (estado.erroDaBusca case final erro?)
      Padding(
        padding: const EdgeInsets.only(top: AppSpacing.sm),
        child: _Aviso(texto: erro, erro: true),
      )
    else if (estado.destinos.isEmpty && !estado.buscando)
      const Padding(
        padding: EdgeInsets.symmetric(vertical: AppSpacing.md),
        child: Text(
          'Nenhum atendimento em aberto encontrado.',
          textAlign: TextAlign.center,
        ),
      )
    else
      ConstrainedBox(
        constraints: const BoxConstraints(maxHeight: 260),
        child: SingleChildScrollView(
          child: Column(
            children: [
              for (final destino in estado.destinos) _linha(estado, destino),
            ],
          ),
        ),
      ),
    if (_midia.tipo != TipoMidia.audio) ...[
      const SizedBox(height: AppSpacing.sm),
      TextField(
        controller: _legenda,
        enabled: !estado.enviando,
        maxLength: maximoDaLegenda,
        minLines: 1,
        maxLines: 3,
        decoration: const InputDecoration(labelText: 'Legenda (opcional)'),
      ),
    ],
  ];

  Widget _linha(EncaminhamentoEstado estado, DestinoDeEncaminhamento destino) {
    final marcado = estado.marcados.contains(destino);
    final habilitado = !estado.enviando && (marcado || !estado.noLimite);
    return CheckboxListTile(
      key: ValueKey('destino-${destino.atendimentoId}'),
      dense: true,
      contentPadding: EdgeInsets.zero,
      value: marcado,
      onChanged: habilitado ? (_) => _controller.alternar(destino) : null,
      secondary: AvatarDoContato(
        nome: destino.nomeParaExibir,
        fotoUrl: destino.fotoUrl,
      ),
      title: Text(
        destino.nomeParaExibir,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
      ),
      subtitle: Text(
        destino.detalhes,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
      ),
    );
  }

  List<Widget> _recusados(EncaminhamentoEstado estado) => [
    Text(
      estado.aceitos > 0
          ? 'Encaminhada para ${estado.aceitos}. Não foi possível encaminhar '
                'para:'
          : 'Não foi possível encaminhar para:',
    ),
    for (final destino in estado.marcados)
      ListTile(
        key: ValueKey('recusado-${destino.atendimentoId}'),
        dense: true,
        contentPadding: EdgeInsets.zero,
        leading: Icon(Icons.error_outline, color: context.colors.danger),
        title: Text(destino.nomeParaExibir),
        subtitle: Text(estado.recusados[destino.atendimentoId] ?? ''),
      ),
  ];
}

/// O arquivo que vai ser encaminhado: imagem reduzida, ou ícone, nome e tamanho.
class _Previa extends StatelessWidget {
  final MidiaMensagem midia;

  const _Previa({required this.midia});

  static const _lado = 56.0;

  @override
  Widget build(BuildContext context) {
    final icone = Icon(switch (midia.tipo) {
      TipoMidia.imagem => Icons.image_outlined,
      TipoMidia.audio => Icons.audiotrack,
      TipoMidia.video => Icons.videocam_outlined,
      TipoMidia.documento => Icons.insert_drive_file_outlined,
    }, size: 28);
    final rotulo = switch (midia.tipo) {
      TipoMidia.imagem => 'Imagem',
      TipoMidia.audio => 'Áudio',
      TipoMidia.video => 'Vídeo',
      TipoMidia.documento => 'Documento',
    };
    return Row(
      children: [
        SizedBox.square(
          dimension: _lado,
          child: midia.tipo != TipoMidia.imagem
              ? icone
              : ClipRRect(
                  borderRadius: AppRadius.sm,
                  child: Image.network(
                    midia.miniaturaUrl.isNotEmpty
                        ? midia.miniaturaUrl
                        : midia.urlAssinada,
                    fit: BoxFit.cover,
                    cacheWidth: 168,
                    errorBuilder: (_, _, _) => icone,
                  ),
                ),
        ),
        const SizedBox(width: AppSpacing.sm),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                midia.nomeArquivo.trim().isEmpty ? rotulo : midia.nomeArquivo,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
              ),
              if (midia.tamanhoLegivel.isNotEmpty)
                Text(
                  midia.tamanhoLegivel,
                  style: Theme.of(context).textTheme.bodySmall,
                ),
            ],
          ),
        ),
      ],
    );
  }
}

class _Aviso extends StatelessWidget {
  final String texto;
  final bool erro;

  const _Aviso({required this.texto, this.erro = false});

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Container(
      padding: const EdgeInsets.all(AppSpacing.sm),
      decoration: BoxDecoration(
        color: erro ? colors.dangerSoft : colors.warningSoft,
        borderRadius: AppRadius.md,
      ),
      child: Text(
        texto,
        style: TextStyle(color: erro ? colors.danger : null, fontSize: 13),
      ),
    );
  }
}
