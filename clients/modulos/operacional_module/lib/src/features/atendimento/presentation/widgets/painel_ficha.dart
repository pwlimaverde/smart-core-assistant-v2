import 'dart:async';

import 'package:dependencies_module/dependencies_module.dart' show GetIt;
import 'package:design_system_module/design_system_module.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it_module/get_it_module.dart';
import 'package:intl/intl.dart';
import 'package:presentation_module/presentation_module.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/errors/atendimento_errors.dart';
import '../../domain/model/documentos_da_conversa.dart';
import '../../domain/model/contato_da_conversa.dart';
import '../../domain/model/evento_timeline.dart';
import '../../domain/model/ficha.dart';
import '../../domain/model/midia_mensagem.dart';
import '../../domain/parameters/ficha_parameters.dart';
import '../../domain/parameters/presenca_parameters.dart';
import '../../domain/usecases/atendimento_usecases.dart';
import '../completar_pelo_cnpj.dart';
import '../controllers/ficha_controller.dart';
import '../escrita_no_quadro.dart';
import 'atendimento_card_content.dart';
import 'atendimento_no_quadro.dart';
import 'avatar_do_contato.dart';
import 'dialogo_valor_campo.dart';
import 'galeria_do_atendimento.dart';

/// Cor a partir do hex do catálogo. Hex inválido cai no padrão em vez de
/// derrubar o painel — uma cor errada não justifica perder a ficha inteira.
Color corDaEtiqueta(String hex) {
  final limpo = hex.replaceFirst('#', '');
  final valor = int.tryParse(limpo, radix: 16);
  if (valor == null || limpo.length != 6) return AppPalette.gold500;
  return Color(0xFF000000 | valor);
}

/// O painel de informações do atendimento, à direita da conversa — o
/// `ws-info` do workspace.
///
/// Abre junto com a conversa, no primeiro clique no cartão: tudo o que se
/// manipula num atendimento está aqui, sem botão extra no cartão. De cima para
/// baixo: quem é o contato, o estado do atendimento (status, prioridade, dono,
/// quadro), a resposta automática, as etiquetas, os campos personalizados, o
/// que a IA encontrou do contato, os arquivos trocados, a história e as
/// anotações internas.
class PainelFicha extends StatelessWidget {
  final FichaController controller;

  /// Largura do painel. `null` ocupa o espaço que quem o embute der — a
  /// metade do painel da conversa; como gaveta, o que couber.
  final double? largura;

  /// Quando vem, o painel ganha o botão de fechar no canto do cabeçalho.
  final VoidCallback? aoFechar;

  /// O cartão e as ações do quadro. Falta quando a conversa foi aberta fora
  /// do quadro (celular, janela estreita): aí o painel mostra só a ficha.
  final AtendimentoNoQuadro? noQuadro;

  /// Quem é o contato, para o cabeçalho quando não há cartão.
  final String nomeDoContato;
  final String telefoneDoContato;
  final String fotoDoContato;

  /// O contato completo, para a seção de contato e cliente. Null enquanto carrega.
  final ContatoDaConversa? contato;

  /// Chamado depois de editar contato ou cliente, para recarregar o cabeçalho.
  final VoidCallback? aoMudarContato;

  /// V3 — CPF/CNPJ que o cliente escreveu na conversa, já validados.
  final List<String> documentos;

  const PainelFicha({
    required this.controller,
    this.largura = 320,
    this.aoFechar,
    this.noQuadro,
    this.nomeDoContato = '',
    this.telefoneDoContato = '',
    this.fotoDoContato = '',
    this.contato,
    this.aoMudarContato,
    this.documentos = const [],
    super.key,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Container(
      width: largura,
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border(left: BorderSide(color: colors.border)),
      ),
      child: BlocBuilder<FichaController, ViewState<FichaAtendimento>>(
        bloc: controller,
        builder: (context, state) => switch (state) {
          InitialState() ||
          LoadingState() => const Center(child: CircularProgressIndicator()),
          // A ficha falha sozinha: a conversa ao lado continua utilizável, e
          // a mensagem precisa dizer que o que caiu foi o painel.
          ErrorState(:final error) => AppErrorView(
            message: error.message,
            onRetry: () => controller.abrir(controller.atendimentoId),
          ),
          SuccessState(:final data) => _Conteudo(
            ficha: data,
            controller: controller,
            painel: this,
          ),
        },
      ),
    );
  }
}

class _Conteudo extends StatelessWidget {
  final FichaAtendimento ficha;
  final FichaController controller;
  final PainelFicha painel;

  const _Conteudo({
    required this.ficha,
    required this.controller,
    required this.painel,
  });

  @override
  Widget build(BuildContext context) {
    final muted = context.colors.fgMuted;
    final noQuadro = painel.noQuadro;
    final estilo = Theme.of(
      context,
    ).textTheme.bodySmall?.copyWith(color: muted, fontSize: 12);

    return ListView(
      padding: EdgeInsets.zero,
      children: [
        _Cabecalho(painel: painel, controller: controller),
        _SecaoContatoECliente(
          controller: controller,
          contato: painel.contato,
          aoMudar: painel.aoMudarContato,
          documentos: painel.documentos,
        ),
        if (noQuadro != null) _SecaoDoAtendimento(noQuadro: noQuadro),
        // D3 — o interruptor da IA vem antes do resto da ficha: é o estado
        // mais consequente da conversa, e é o que alguém vem procurar aqui
        // quando o bot parou de responder só nesta thread.
        _Secao(
          titulo: 'Resposta automática',
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              // F3 — a IA do CONTATO desligada cala o bot em todas as
              // conversas dele, mesmo com o interruptor da conversa ligado.
              if (painel.contato?.iaAtiva == false) const _AvisoIaDoContato(),
              _BotDaConversa(ficha: ficha, controller: controller),
            ],
          ),
        ),
        _Secao(
          titulo: 'Etiquetas',
          acao: IconButton(
            icon: const Icon(Icons.add, size: 16),
            tooltip: 'Nova etiqueta',
            visualDensity: VisualDensity.compact,
            onPressed: () => _abrirCriacaoEtiqueta(context, controller),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (ficha.aplicadas.isEmpty)
                Text('Nenhuma etiqueta nesta conversa.', style: estilo)
              else
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    for (final etiqueta in ficha.aplicadas)
                      _Chip(
                        etiqueta: etiqueta,
                        // Tirar a etiqueta é a ação de quem já a colou;
                        // oferecer o X direto evita um menu para desfazer um
                        // clique.
                        aoRemover: () => _alternar(
                          context,
                          controller,
                          etiqueta.id,
                          aplicar: false,
                        ),
                      ),
                  ],
                ),
              if (ficha.disponiveis.isNotEmpty) ...[
                const SizedBox(height: AppSpacing.md),
                Text(
                  'Colar nesta conversa',
                  style: Theme.of(
                    context,
                  ).textTheme.labelSmall?.copyWith(color: muted),
                ),
                const SizedBox(height: 6),
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    for (final etiqueta in ficha.disponiveis)
                      _EtiquetaParaColar(
                        etiqueta: etiqueta,
                        aoColar: () => _alternar(
                          context,
                          controller,
                          etiqueta.id,
                          aplicar: true,
                        ),
                      ),
                  ],
                ),
              ],
            ],
          ),
        ),
        // N9 E13 — os campos que o tenant desenhou para o cartão: o conteúdo
        // da conversa (número do pedido, data de retorno). Clicar edita.
        if (ficha.campos.isNotEmpty)
          _Secao(
            titulo: 'Campos personalizados',
            child: Column(
              children: [
                for (final campo in ficha.campos)
                  _LinhaDeCampo(campo: campo, controller: controller),
              ],
            ),
          ),
        // O "Análise de IA" do cartão do Trello no painel antigo: o que a IA
        // leu da conversa e o que o motor decidiu por último.
        if (!ficha.analise.vazia) _SecaoDaAnalise(analise: ficha.analise),
        // P15 — o que a IA encontrou do contato nas conversas e não tem coluna
        // no cadastro. Só de leitura: é pista, não cadastro.
        if (ficha.dadosDoContato.isNotEmpty)
          _Secao(
            titulo: 'Dados do contato',
            dica: 'Dados que a IA encontrou nas conversas.',
            child: Column(
              children: [
                for (final entrada in ficha.dadosDoContato.entries)
                  CampoDoPainel(chave: entrada.key, valor: entrada.value),
              ],
            ),
          ),
        if (GetIt.instance.isRegistered<ListarMidiasUsecase>())
          _SecaoDeMidia(atendimentoId: controller.atendimentoId),
        _Secao(
          titulo: 'Anotações',
          dica: 'Internas: o contato nunca as vê.',
          acao: IconButton(
            icon: const Icon(Icons.note_add_outlined, size: 16),
            tooltip: 'Anotar',
            visualDensity: VisualDensity.compact,
            onPressed: () => _abrirNota(context, controller),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (ficha.notas.isEmpty)
                Text('Nada anotado ainda.', style: estilo)
              else
                for (final nota in ficha.notas) ...[
                  _Nota(nota: nota, controller: controller),
                  const SizedBox(height: 6),
                ],
            ],
          ),
        ),
        _Secao(
          titulo: 'História',
          acao: IconButton(
            icon: const Icon(Icons.history, size: 16),
            tooltip: 'Ver a história do atendimento',
            visualDensity: VisualDensity.compact,
            onPressed: () => _abrirTimeline(context, controller.atendimentoId),
          ),
          child: Text(
            'Aberto, movido, anotado, etiquetado e encerrado — com quem e '
            'quando.',
            style: estilo,
          ),
        ),
      ],
    );
  }
}

/// O topo do painel: avatar grande, nome, telefone e os atalhos.
class _Cabecalho extends StatelessWidget {
  final PainelFicha painel;
  final FichaController controller;

  const _Cabecalho({required this.painel, required this.controller});

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final resumo = painel.noQuadro?.resumo;
    final nome =
        resumo?.nomeParaExibir ??
        (painel.nomeDoContato.isNotEmpty
            ? painel.nomeDoContato
            : 'Atendimento #${controller.atendimentoId}');
    final telefone = resumo?.contatoTelefone ?? painel.telefoneDoContato;
    final foto = resumo?.contatoFotoUrl ?? painel.fotoDoContato;
    final fechar = painel.aoFechar;

    return Container(
      padding: const EdgeInsets.fromLTRB(20, 24, 20, 16),
      decoration: BoxDecoration(
        border: Border(bottom: BorderSide(color: colors.border)),
      ),
      child: Stack(
        children: [
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Center(
                child: AvatarDoContato(nome: nome, fotoUrl: foto, raio: 38),
              ),
              const SizedBox(height: 12),
              Text(
                nome,
                textAlign: TextAlign.center,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: 16,
                  fontWeight: FontWeight.w600,
                  height: 1.2,
                  color: colors.fgStrong,
                ),
              ),
              if (telefone.isNotEmpty && telefone != nome) ...[
                const SizedBox(height: 3),
                Text(
                  telefone,
                  textAlign: TextAlign.center,
                  style: TextStyle(fontSize: 12, color: colors.fgMuted),
                ),
              ],
              const SizedBox(height: 12),
              Row(
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  if (GetIt.instance.isRegistered<ListarMidiasUsecase>())
                    _BotaoRedondo(
                      icone: Icons.perm_media_outlined,
                      dica: 'Arquivos da conversa',
                      aoTocar: () => GaleriaDoAtendimento.abrir(
                        context,
                        controller.atendimentoId,
                      ),
                    ),
                  _BotaoRedondo(
                    icone: Icons.history,
                    dica: 'História do atendimento',
                    aoTocar: () =>
                        _abrirTimeline(context, controller.atendimentoId),
                  ),
                  _BotaoRedondo(
                    icone: Icons.sticky_note_2_outlined,
                    dica: 'Nova anotação',
                    aoTocar: () => _abrirNota(context, controller),
                  ),
                ],
              ),
            ],
          ),
          if (fechar != null)
            Positioned(
              top: -12,
              right: -12,
              child: IconButton(
                icon: const Icon(Icons.close, size: 18),
                tooltip: 'Fechar os detalhes (Esc)',
                onPressed: fechar,
              ),
            ),
        ],
      ),
    );
  }
}

class _BotaoRedondo extends StatelessWidget {
  final IconData icone;
  final String dica;
  final VoidCallback aoTocar;

  const _BotaoRedondo({
    required this.icone,
    required this.dica,
    required this.aoTocar,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 4),
      child: Tooltip(
        message: dica,
        child: Material(
          color: colors.chip,
          shape: const CircleBorder(),
          child: InkWell(
            customBorder: const CircleBorder(),
            onTap: aoTocar,
            child: SizedBox(
              width: 34,
              height: 34,
              child: Icon(icone, size: 16, color: colors.accentHover),
            ),
          ),
        ),
      ),
    );
  }
}

/// Uma seção do painel (`ws-info__sec`): título miúdo em caixa alta, uma ação
/// opcional à direita e o conteúdo.
class _Secao extends StatelessWidget {
  final String titulo;
  final String? dica;
  final Widget? acao;
  final Widget child;

  const _Secao({
    required this.titulo,
    required this.child,
    this.dica,
    this.acao,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Container(
      padding: const EdgeInsets.fromLTRB(20, 12, 12, 16),
      decoration: BoxDecoration(
        border: Border(bottom: BorderSide(color: colors.border)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SizedBox(
            height: 32,
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    titulo.toUpperCase(),
                    style: TextStyle(
                      fontSize: 10,
                      fontWeight: FontWeight.w700,
                      letterSpacing: 1.2,
                      color: colors.fgMuted,
                    ),
                  ),
                ),
                ?acao,
              ],
            ),
          ),
          if (dica case final texto?) ...[
            Text(texto, style: TextStyle(fontSize: 11, color: colors.fgSubtle)),
            const SizedBox(height: 6),
          ],
          Padding(padding: const EdgeInsets.only(right: 8), child: child),
        ],
      ),
    );
  }
}

/// Uma linha chave/valor do painel (`ws-info__field`).
/// A análise da IA da conversa, só de leitura.
class _SecaoDaAnalise extends StatelessWidget {
  final AnaliseDaIa analise;

  const _SecaoDaAnalise({required this.analise});

  static String _pct(double v) => '${(v * 100).round()}%';

  static const _atos = {
    'transferir': 'Transferiu',
    'responder': 'Respondeu',
    'coletar': 'Pediu dados',
    'social': 'Conversa social',
    'sem_info': 'Sem informação',
    'barrada': 'Barrou a mensagem',
    // Registros só de análise trazem a decisão, não o ato.
    'respondida': 'Respondeu',
    'transferida': 'Transferiu',
    'a_revisar': 'Resposta a revisar',
  };

  @override
  Widget build(BuildContext context) {
    final decisao = analise.ultimaDecisao;
    return _Secao(
      titulo: 'Análise da IA',
      dica: 'O que a IA leu nas mensagens desta conversa.',
      child: Column(
        children: [
          if (analise.sentimentoLabel.isNotEmpty)
            CampoDoPainel(
              chave: 'Sentimento',
              valor: analise.sentimentoNota > 0
                  ? '${analise.sentimentoLabel} (${analise.sentimentoNota})'
                  : analise.sentimentoLabel,
            ),
          if (decisao != null)
            CampoDoPainel(
              chave: 'Última decisão',
              valor: [
                _atos[decisao.ato] ??
                    (decisao.transferiu ? 'Transferiu' : decisao.ato),
                if (decisao.motivo.isNotEmpty) decisao.motivo,
                if (decisao.motor.isNotEmpty) 'motor ${decisao.motor}',
              ].where((t) => t.isNotEmpty).join(' · '),
            ),
          for (final i in analise.intencoes)
            CampoDoPainel(
              chave: 'Intenção',
              valor:
                  '${i.tipo} · ${_pct(i.confianca)}'
                  '${i.vezes > 1 ? ' · ${i.vezes}×' : ''}',
            ),
          for (final e in analise.entidades)
            CampoDoPainel(chave: e.tipo, valor: e.valor),
        ],
      ),
    );
  }
}

class CampoDoPainel extends StatelessWidget {
  final String chave;
  final String valor;
  final Widget? trailing;

  const CampoDoPainel({
    super.key,
    required this.chave,
    required this.valor,
    this.trailing,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 6),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(chave, style: TextStyle(fontSize: 12, color: colors.fgMuted)),
          const SizedBox(width: 12),
          Expanded(
            child: Text(
              valor,
              textAlign: TextAlign.right,
              style: TextStyle(
                fontSize: 12,
                fontWeight: FontWeight.w500,
                color: colors.fgStrong,
              ),
            ),
          ),
          ?trailing,
        ],
      ),
    );
  }
}

/// O estado do atendimento, editável ali mesmo: status, prioridade, dono e
/// quadro. É o que o menu do cartão fazia, agora à vista.
class _SecaoDoAtendimento extends StatelessWidget {
  final AtendimentoNoQuadro noQuadro;

  const _SecaoDoAtendimento({required this.noQuadro});

  Future<void> _rodar(
    BuildContext context,
    Future<String?> Function() acao,
  ) async {
    final messenger = ScaffoldMessenger.of(context);
    final erro = await acao();
    if (erro != null) {
      messenger.showSnackBar(SnackBar(content: Text(erro)));
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final a = noQuadro.resumo;
    final escreve = quadroPodeEscrever();
    final fluxo = noQuadro.fluxoRotulo;

    return _Secao(
      titulo: 'Atendimento',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _LinhaComMenu<String>(
            chave: 'Status',
            valor: rotuloDoStatus(a.status),
            dica: 'Mudar o status',
            habilitado: escreve,
            opcoes: [
              for (final entrada in rotulosDeStatus.entries)
                // Arquivar é curadoria do histórico, não do atendimento.
                if (entrada.key != a.status && entrada.key != 'arquivado')
                  (entrada.key, entrada.value),
            ],
            aoEscolher: (s) => _rodar(context, () => noQuadro.definirStatus(s)),
          ),
          _LinhaComMenu<String>(
            chave: 'Prioridade',
            valorWidget: TagDePrioridade(prioridade: a.prioridade),
            dica: 'Mudar a prioridade',
            habilitado: escreve,
            opcoes: [
              for (final (valor, rotulo) in prioridadesOferecidas)
                if (valor != a.prioridade) (valor, rotulo),
            ],
            aoEscolher: (p) =>
                _rodar(context, () => noQuadro.definirPrioridade(p)),
          ),
          CampoDoPainel(
            chave: 'Atendente',
            valor: a.atendenteNome.isNotEmpty
                ? a.atendenteNome
                : (a.atendenteHumanoId != null ? 'Atribuído' : 'Sem atendente'),
          ),
          if (noQuadro.etapaNome.isNotEmpty)
            CampoDoPainel(chave: 'Etapa', valor: noQuadro.etapaNome),
          if (fluxo.isNotEmpty) CampoDoPainel(chave: 'Quadro', valor: fluxo),
          CampoDoPainel(
            chave: 'Aberto em',
            valor: DateFormat('dd/MM/yyyy HH:mm').format(a.dataInicio),
          ),
          if (escreve) ...[
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                if (a.atendenteHumanoId == null)
                  BotaoDeAcao(
                    rotulo: 'Assumir',
                    icone: Icons.person_add_alt_1_outlined,
                    tom: TomDaAcao.ouro,
                    aoTocar: () =>
                        _rodar(context, () => noQuadro.assumir(true)),
                  )
                else
                  BotaoDeAcao(
                    rotulo: 'Devolver à fila',
                    icone: Icons.undo,
                    aoTocar: () =>
                        _rodar(context, () => noQuadro.assumir(false)),
                  ),
                if (a.revisaoPendente)
                  BotaoDeAcao(
                    rotulo: 'Marcar como revisada',
                    icone: Icons.rate_review_outlined,
                    tom: TomDaAcao.sucesso,
                    aoTocar: () => _rodar(context, noQuadro.marcarRevisado),
                  ),
              ],
            ),
          ],
          if (a.revisaoPendente && !escreve)
            Text(
              'A IA respondeu com pouca confiança.',
              style: TextStyle(fontSize: 11, color: colors.warning),
            ),
        ],
      ),
    );
  }
}

/// Uma linha chave/valor em que o valor abre um menu de opções.
class _LinhaComMenu<T> extends StatelessWidget {
  final String chave;
  final String? valor;
  final Widget? valorWidget;
  final String dica;
  final bool habilitado;
  final List<(T, String)> opcoes;
  final void Function(T) aoEscolher;

  const _LinhaComMenu({
    required this.chave,
    required this.dica,
    required this.habilitado,
    required this.opcoes,
    required this.aoEscolher,
    this.valor,
    this.valorWidget,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final mostrado =
        valorWidget ??
        Text(
          valor ?? '',
          style: TextStyle(
            fontSize: 12,
            fontWeight: FontWeight.w500,
            color: colors.fgStrong,
          ),
        );
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 2),
      child: Row(
        children: [
          Text(chave, style: TextStyle(fontSize: 12, color: colors.fgMuted)),
          const Spacer(),
          if (!habilitado || opcoes.isEmpty)
            Padding(padding: const EdgeInsets.all(4), child: mostrado)
          else
            PopupMenuButton<T>(
              tooltip: dica,
              onSelected: aoEscolher,
              itemBuilder: (_) => [
                for (final (v, rotulo) in opcoes)
                  PopupMenuItem(value: v, child: Text(rotulo)),
              ],
              child: Padding(
                padding: const EdgeInsets.all(4),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    mostrado,
                    Icon(Icons.expand_more, size: 16, color: colors.fgMuted),
                  ],
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// O tom de um botão de ação do workspace (`ws-qa`).
enum TomDaAcao { neutro, ouro, sucesso, perigo }

/// Botão de ação do workspace — a faixa de ações rápidas da conversa e as
/// ações do painel de informações.
class BotaoDeAcao extends StatelessWidget {
  final String rotulo;
  final IconData icone;
  final TomDaAcao tom;
  final VoidCallback? aoTocar;

  const BotaoDeAcao({
    super.key,
    required this.rotulo,
    required this.icone,
    required this.aoTocar,
    this.tom = TomDaAcao.neutro,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final (fundo, cor, borda) = switch (tom) {
      TomDaAcao.ouro => (
        colors.accentSoft,
        colors.accentHover,
        colors.accent.withValues(alpha: 0.3),
      ),
      TomDaAcao.sucesso => (
        colors.successSoft,
        colors.success,
        colors.success.withValues(alpha: 0.3),
      ),
      TomDaAcao.perigo => (
        colors.dangerSoft,
        colors.danger,
        colors.danger.withValues(alpha: 0.25),
      ),
      TomDaAcao.neutro => (colors.chip, colors.fg, colors.border),
    };
    return Material(
      color: fundo,
      shape: RoundedRectangleBorder(
        borderRadius: AppRadius.md,
        side: BorderSide(color: borda),
      ),
      child: InkWell(
        borderRadius: AppRadius.md,
        onTap: aoTocar,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icone, size: 13, color: cor),
              const SizedBox(width: 6),
              Text(
                rotulo,
                style: TextStyle(
                  fontSize: 11,
                  fontWeight: FontWeight.w500,
                  color: cor,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Os arquivos da conversa em miniatura (`MÍDIA & ARQUIVOS`), com o "ver
/// tudo" que abre a galeria.
class _SecaoDeMidia extends StatefulWidget {
  final int atendimentoId;

  const _SecaoDeMidia({required this.atendimentoId});

  @override
  State<_SecaoDeMidia> createState() => _SecaoDeMidiaState();
}

class _SecaoDeMidiaState extends State<_SecaoDeMidia> {
  late final Future<ReturnSuccessOrError<List<MidiaMensagem>, MidiasError>>
  _futuro = inject<ListarMidiasUsecase>()(
    ListarMidiasParameters(atendimentoId: widget.atendimentoId),
  );

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return _Secao(
      titulo: 'Mídia & arquivos',
      acao: TextButton(
        onPressed: () =>
            GaleriaDoAtendimento.abrir(context, widget.atendimentoId),
        child: const Text('ver tudo', style: TextStyle(fontSize: 11)),
      ),
      child:
          FutureBuilder<ReturnSuccessOrError<List<MidiaMensagem>, MidiasError>>(
            future: _futuro,
            builder: (context, snapshot) {
              final midias = switch (snapshot.data) {
                Success(:final value) => value,
                _ => const <MidiaMensagem>[],
              };
              if (midias.isEmpty) {
                return Text(
                  snapshot.hasData
                      ? 'Nenhum arquivo nesta conversa.'
                      : 'Carregando…',
                  style: TextStyle(fontSize: 12, color: colors.fgMuted),
                );
              }
              return GridView.count(
                crossAxisCount: 3,
                shrinkWrap: true,
                physics: const NeverScrollableScrollPhysics(),
                mainAxisSpacing: 6,
                crossAxisSpacing: 6,
                children: [
                  for (final m in midias.take(6))
                    InkWell(
                      onTap: () => GaleriaDoAtendimento.abrir(
                        context,
                        widget.atendimentoId,
                      ),
                      child: ClipRRect(
                        borderRadius: AppRadius.sm,
                        child: m.tipo == TipoMidia.imagem
                            ? Image.network(
                                m.urlAssinada,
                                fit: BoxFit.cover,
                                errorBuilder: (_, _, _) =>
                                    _MiniaturaSemImagem(midia: m),
                              )
                            : _MiniaturaSemImagem(midia: m),
                      ),
                    ),
                ],
              );
            },
          ),
    );
  }
}

class _MiniaturaSemImagem extends StatelessWidget {
  final MidiaMensagem midia;

  const _MiniaturaSemImagem({required this.midia});

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final icone = switch (midia.tipo) {
      TipoMidia.audio => Icons.graphic_eq,
      TipoMidia.video => Icons.movie_outlined,
      TipoMidia.imagem => Icons.image_outlined,
      TipoMidia.documento => Icons.description_outlined,
    };
    return Container(
      color: colors.chip,
      alignment: Alignment.center,
      child: Icon(icone, color: colors.accentHover),
    );
  }
}

class _Nota extends StatelessWidget {
  final Nota nota;
  final FichaController controller;

  const _Nota({required this.nota, required this.controller});

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Container(
      padding: const EdgeInsets.fromLTRB(10, 6, 2, 8),
      decoration: BoxDecoration(
        color: colors.warningSoft,
        borderRadius: AppRadius.md,
        border: Border(left: BorderSide(color: colors.warning, width: 3)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  _quando(nota.criadoEm),
                  style: TextStyle(fontSize: 10.5, color: colors.fgMuted),
                ),
              ),
              // P5 — nota escrita errada ficava para sempre.
              IconButton(
                icon: const Icon(Icons.delete_outline, size: 16),
                tooltip: 'Excluir anotação',
                visualDensity: VisualDensity.compact,
                onPressed: () => _excluirNota(context, controller, nota.id),
              ),
            ],
          ),
          Text(
            nota.texto,
            style: TextStyle(fontSize: 12.5, color: colors.fgStrong),
          ),
        ],
      ),
    );
  }
}

/// Quando a nota foi escrita, em linguagem de quem lê.
String _quando(DateTime quando) {
  final minutos = DateTime.now().difference(quando).inMinutes;
  if (minutos < 1) return 'agora';
  if (minutos < 60) return 'há $minutos min';
  final horas = minutos ~/ 60;
  if (horas < 24) return 'há ${horas}h';
  final dias = horas ~/ 24;
  return dias == 1 ? 'ontem' : 'há $dias dias';
}

/// D3 — o interruptor da IA nesta conversa.
///
/// Assumir o atendimento desliga o bot automaticamente, e por muito tempo nada
/// devolvia o valor: a conversa que passou por um humano ficava sem IA para
/// sempre, sem tela para reverter. Este é o caminho de volta.
///
/// A tranca do `desatribuir` continua de pé no servidor — devolver o cartão
/// não religa sozinho. O que existe agora é uma ação deliberada.
class _BotDaConversa extends StatelessWidget {
  final FichaAtendimento ficha;
  final FichaController controller;

  const _BotDaConversa({required this.ficha, required this.controller});

  @override
  Widget build(BuildContext context) {
    final ligado = ficha.botPodeAtender;
    final colors = context.colors;

    return Row(
      children: [
        Icon(
          ligado ? Icons.smart_toy_outlined : Icons.smart_toy,
          size: 18,
          color: ligado ? colors.accent : colors.warning,
        ),
        const SizedBox(width: AppSpacing.sm),
        Expanded(
          child: Text(
            ligado
                ? 'A IA responde nesta conversa.'
                : 'A IA está calada nesta conversa.',
            style: TextStyle(
              fontSize: 12,
              color: ligado ? colors.fg : colors.warning,
            ),
          ),
        ),
        Switch(
          value: ligado,
          onChanged: (v) => _definirBot(context, controller, v),
        ),
      ],
    );
  }
}

/// F3 — aviso de que a IA está desligada para este contato.
///
/// Sem interruptor aqui: ligar a IA do contato é cadastro (`clientes:write`)
/// e fica na tela Contatos; a ficha só explica por que o bot não responde.
class _AvisoIaDoContato extends StatelessWidget {
  const _AvisoIaDoContato();

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Padding(
      padding: const EdgeInsets.only(bottom: AppSpacing.sm),
      child: Row(
        key: const ValueKey('aviso-ia-do-contato'),
        children: [
          Icon(Icons.info_outline, size: 16, color: colors.warning),
          const SizedBox(width: AppSpacing.sm),
          Expanded(
            child: Text(
              'A IA está desligada para este contato, em todas as conversas. '
              'Para ligar, use a tela Contatos.',
              style: TextStyle(fontSize: 12, color: colors.warning),
            ),
          ),
        ],
      ),
    );
  }
}

/// Abre o diálogo de anotação — a ação rápida "Nota" da conversa.
Future<void> abrirDialogoDeNota(
  BuildContext context,
  FichaController controller,
) => _abrirNota(context, controller);

/// Abre o diálogo de etiqueta nova — a ação rápida "Etiqueta" da conversa.
Future<void> abrirDialogoDeEtiqueta(
  BuildContext context,
  FichaController controller,
) => _abrirCriacaoEtiqueta(context, controller);

/// Cola ou tira uma etiqueta — a ação rápida "Etiqueta" da conversa.
Future<void> alternarEtiqueta(
  BuildContext context,
  FichaController controller,
  int etiquetaId, {
  required bool aplicar,
}) => _alternar(context, controller, etiquetaId, aplicar: aplicar);

/// Sem diálogo de confirmação, ao contrário do interruptor da conexão.
///
/// Lá o desligamento cala um número inteiro e quem esbarrou no controle não
/// descobriria pelo silêncio. Aqui o efeito é de uma conversa só, está à vista
/// de quem a está lendo, e é reversível no mesmo clique — pedir confirmação
/// seria atrito numa ação que o atendente toma o tempo todo.
Future<void> _definirBot(
  BuildContext context,
  FichaController controller,
  bool habilitado,
) async {
  final messenger = ScaffoldMessenger.of(context);
  final erro = await controller.definirBot(habilitado);
  if (erro != null) {
    messenger.showSnackBar(SnackBar(content: Text(erro.message)));
  }
}

Future<void> _alternar(
  BuildContext context,
  FichaController controller,
  int etiquetaId, {
  required bool aplicar,
}) async {
  final messenger = ScaffoldMessenger.of(context);
  final erro = await controller.alternar(
    etiquetaId: etiquetaId,
    aplicar: aplicar,
  );
  if (erro != null) {
    messenger.showSnackBar(SnackBar(content: Text(erro.message)));
  }
}

/// Cores oferecidas para etiqueta nova.
///
/// Lista fechada, como as colunas do quadro: a cor serve para distinguir de
/// relance, e uma paleta repetida entre tenants faz isso melhor que um
/// arco-íris escolhido a dedo.
const coresDeEtiqueta = <String>[
  '#a98f71',
  '#ef4444',
  '#f59e0b',
  '#10b981',
  '#3b82f6',
  '#8b5cf6',
];

Future<void> _abrirCriacaoEtiqueta(
  BuildContext context,
  FichaController controller,
) async {
  final nome = TextEditingController();
  var cor = coresDeEtiqueta.first;
  String? erro;
  var salvando = false;

  await showDialog<void>(
    context: context,
    builder: (dialogContext) => DialogoComCampos(
      campos: [nome],
      builder: (dialogContext) => StatefulBuilder(
        builder: (stateCtx, setStateDialog) => AlertDialog(
          title: const Text('Nova etiqueta'),
          content: SizedBox(
            width: 400,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                AppTextField(
                  label: 'Nome',
                  hint: 'ex: aguardando pagamento',
                  controller: nome,
                ),
                const SizedBox(height: AppSpacing.md),
                Wrap(
                  spacing: AppSpacing.sm,
                  children: [
                    for (final opcao in coresDeEtiqueta)
                      InkWell(
                        onTap: () => setStateDialog(() => cor = opcao),
                        customBorder: const CircleBorder(),
                        child: Container(
                          width: 30,
                          height: 30,
                          decoration: BoxDecoration(
                            color: corDaEtiqueta(opcao),
                            shape: BoxShape.circle,
                            border: Border.all(
                              color: opcao == cor
                                  ? Theme.of(stateCtx).colorScheme.primary
                                  : Colors.transparent,
                              width: 3,
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
                if (erro case final msg?) ...[
                  const SizedBox(height: AppSpacing.md),
                  Text(
                    msg,
                    style: TextStyle(
                      color: Theme.of(stateCtx).colorScheme.error,
                    ),
                  ),
                ],
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: salvando
                  ? null
                  : () => Navigator.of(dialogContext).pop(),
              child: const Text('Cancelar'),
            ),
            PrimaryButton(
              label: 'Criar',
              expand: false,
              isLoading: salvando,
              onPressed: salvando
                  ? null
                  : () async {
                      if (nome.text.trim().isEmpty) {
                        setStateDialog(
                          () => erro = 'Informe o nome da etiqueta.',
                        );
                        return;
                      }
                      final navigator = Navigator.of(dialogContext);
                      setStateDialog(() {
                        salvando = true;
                        erro = null;
                      });
                      final falha = await controller.criarEtiqueta(
                        nome: nome.text.trim(),
                        cor: cor,
                      );
                      if (falha != null) {
                        if (stateCtx.mounted) {
                          setStateDialog(() {
                            salvando = false;
                            erro = falha.message;
                          });
                        }
                        return;
                      }
                      navigator.pop();
                    },
            ),
          ],
        ),
      ),
    ),
  );
}

Future<void> _abrirNota(
  BuildContext context,
  FichaController controller,
) async {
  final texto = TextEditingController();
  String? erro;
  var salvando = false;

  await showDialog<void>(
    context: context,
    builder: (dialogContext) => DialogoComCampos(
      campos: [texto],
      builder: (dialogContext) => StatefulBuilder(
        builder: (stateCtx, setStateDialog) => AlertDialog(
          title: const Text('Anotar'),
          content: SizedBox(
            width: 460,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                TextField(
                  controller: texto,
                  maxLines: 6,
                  minLines: 3,
                  autofocus: true,
                  decoration: const InputDecoration(
                    labelText: 'O que registrar',
                    alignLabelWithHint: true,
                    border: OutlineInputBorder(),
                    helperText: 'Só a equipe vê. O contato, nunca.',
                  ),
                ),
                if (erro case final msg?) ...[
                  const SizedBox(height: AppSpacing.md),
                  Text(
                    msg,
                    style: TextStyle(
                      color: Theme.of(stateCtx).colorScheme.error,
                    ),
                  ),
                ],
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: salvando
                  ? null
                  : () => Navigator.of(dialogContext).pop(),
              child: const Text('Cancelar'),
            ),
            PrimaryButton(
              label: 'Salvar',
              expand: false,
              isLoading: salvando,
              onPressed: salvando
                  ? null
                  : () async {
                      if (texto.text.trim().isEmpty) {
                        setStateDialog(() => erro = 'Escreva a anotação.');
                        return;
                      }
                      final navigator = Navigator.of(dialogContext);
                      setStateDialog(() {
                        salvando = true;
                        erro = null;
                      });
                      final falha = await controller.anotar(texto.text.trim());
                      if (falha != null) {
                        if (stateCtx.mounted) {
                          setStateDialog(() {
                            salvando = false;
                            erro = falha.message;
                          });
                        }
                        return;
                      }
                      navigator.pop();
                    },
            ),
          ],
        ),
      ),
    ),
  );
}

class _Chip extends StatelessWidget {
  final Etiqueta etiqueta;
  final VoidCallback aoRemover;

  const _Chip({required this.etiqueta, required this.aoRemover});

  @override
  Widget build(BuildContext context) {
    final cor = corDaEtiqueta(etiqueta.cor);
    final rotulo = Text(
      etiqueta.nome,
      style: TextStyle(
        fontSize: 11,
        fontWeight: FontWeight.w600,
        color: Color.lerp(cor, Colors.black, 0.25),
      ),
    );
    return Container(
      padding: const EdgeInsets.fromLTRB(8, 3, 2, 3),
      decoration: BoxDecoration(
        color: cor.withValues(alpha: 0.12),
        borderRadius: AppRadius.pill,
        border: Border.all(color: cor.withValues(alpha: 0.45)),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          CircleAvatar(radius: 4, backgroundColor: cor),
          const SizedBox(width: 5),
          // P14 — a etiqueta que a IA colocou se distingue da que uma pessoa
          // pôs. Tirá-la impede a IA de recolocar nesta conversa.
          if (etiqueta.aplicadaPelaIa)
            Tooltip(
              message:
                  'Aplicada pela IA. Se tirar, ela não volta nesta conversa.',
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  rotulo,
                  const SizedBox(width: 3),
                  Icon(Icons.auto_awesome, size: 11, color: cor),
                ],
              ),
            )
          else
            rotulo,
          InkWell(
            customBorder: const CircleBorder(),
            onTap: aoRemover,
            child: Tooltip(
              message: 'Tirar desta conversa',
              child: Padding(
                padding: const EdgeInsets.all(3),
                child: Icon(
                  Icons.close,
                  size: 12,
                  color: context.colors.fgMuted,
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// Etiqueta do catálogo que ainda não está na conversa: um toque a cola.
class _EtiquetaParaColar extends StatelessWidget {
  final Etiqueta etiqueta;
  final VoidCallback aoColar;

  const _EtiquetaParaColar({required this.etiqueta, required this.aoColar});

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final cor = corDaEtiqueta(etiqueta.cor);
    return Material(
      color: colors.card,
      shape: RoundedRectangleBorder(
        borderRadius: AppRadius.pill,
        side: BorderSide(color: colors.border),
      ),
      child: InkWell(
        customBorder: const StadiumBorder(),
        onTap: aoColar,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(Icons.add, size: 11, color: cor),
              const SizedBox(width: 3),
              Text(
                etiqueta.nome,
                style: TextStyle(fontSize: 11, color: colors.fg),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Um campo do cartão no painel: nome à esquerda, valor à direita, e o toque
/// que abre a edição.
class _LinhaDeCampo extends StatelessWidget {
  final ValorCampo campo;
  final FichaController controller;

  const _LinhaDeCampo({required this.campo, required this.controller});

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;

    return InkWell(
      borderRadius: AppRadius.sm,
      onTap: () => abrirEdicaoDeValor(context, campo, controller),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 6),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Flexible(
              child: Text(
                campo.nome,
                style: TextStyle(fontSize: 12, color: colors.fgMuted),
                overflow: TextOverflow.ellipsis,
              ),
            ),
            if (campo.obrigatorio && !campo.preenchido) ...[
              const SizedBox(width: 4),
              Tooltip(
                message: 'Campo obrigatório',
                child: Icon(
                  Icons.error_outline,
                  size: 13,
                  color: colors.warning,
                ),
              ),
            ],
            // De onde veio o valor muda o quanto se confia nele: um número
            // que a IA deduziu de "acho que foi o 12345" merece um olhar
            // antes de virar decisão.
            if (campo.veioDaIa && campo.preenchido) ...[
              const SizedBox(width: 4),
              Tooltip(
                message:
                    'Preenchido pela IA '
                    '(confiança ${(campo.confianca * 100).round()}%)',
                child: Icon(Icons.auto_awesome, size: 13, color: colors.accent),
              ),
            ],
            const SizedBox(width: 12),
            Expanded(
              child: Text(
                campo.preenchido ? _legivel(campo) : 'Não informado',
                textAlign: TextAlign.right,
                style: TextStyle(
                  fontSize: 12,
                  fontWeight: campo.preenchido
                      ? FontWeight.w500
                      : FontWeight.normal,
                  color: campo.preenchido ? colors.fgStrong : colors.fgSubtle,
                  fontStyle: campo.preenchido
                      ? FontStyle.normal
                      : FontStyle.italic,
                ),
              ),
            ),
            const SizedBox(width: 6),
            Icon(Icons.edit_outlined, size: 14, color: colors.fgSubtle),
          ],
        ),
      ),
    );
  }

  /// O valor como gente lê.
  ///
  /// O JSON cru serve à máquina: `"cartao"` com aspas, `true` em inglês, e o
  /// id de uma opção em vez do rótulo que a pessoa escolheu.
  String _legivel(ValorCampo c) {
    final bruto = c.valorJson;
    final semAspas =
        bruto.startsWith('"') && bruto.endsWith('"') && bruto.length >= 2
        ? bruto.substring(1, bruto.length - 1)
        : bruto;

    return switch (c.tipo) {
      'booleano' => semAspas == 'true' ? 'Sim' : 'Não',
      'lista' =>
        c.opcoes.where((o) => o.id == semAspas).map((o) => o.rotulo).firstOrNull
            // Opção que saiu do catálogo depois de preenchida: mostra o id, que
            // é o que está gravado, em vez de esconder o valor.
            ??
            semAspas,
      _ => semAspas,
    };
  }
}

/// P5 — confirma antes de apagar: anotação some para todo mundo.
Future<void> _excluirNota(
  BuildContext context,
  FichaController controller,
  int notaId,
) async {
  final messenger = ScaffoldMessenger.of(context);
  final confirmou = await showDialog<bool>(
    context: context,
    builder: (dialogo) => AlertDialog(
      title: const Text('Excluir a anotação?'),
      content: const Text(
        'Exclusão definitiva: ela some para todos os atendentes e não pode '
        'ser restaurada. O registro fica na auditoria.',
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(dialogo).pop(false),
          child: const Text('Cancelar'),
        ),
        FilledButton(
          onPressed: () => Navigator.of(dialogo).pop(true),
          child: const Text('Excluir'),
        ),
      ],
    ),
  );
  if (confirmou != true) return;
  final erro = await controller.removerNota(notaId);
  if (erro != null) {
    messenger.showSnackBar(SnackBar(content: Text(erro.message)));
  }
}

/// P5 — a história do atendimento, do jeito que a v1 mostrava: aberto, movido,
/// anotado, etiquetado, encerrado.
Future<void> _abrirTimeline(BuildContext context, int atendimentoId) {
  return showDialog<void>(
    context: context,
    builder: (_) => Dialog(
      child: SizedBox(
        width: 560,
        height: 480,
        child: _Timeline(atendimentoId: atendimentoId),
      ),
    ),
  );
}

class _Timeline extends StatefulWidget {
  final int atendimentoId;

  const _Timeline({required this.atendimentoId});

  @override
  State<_Timeline> createState() => _TimelineState();
}

class _TimelineState extends State<_Timeline> {
  late Future<ReturnSuccessOrError<List<EventoDaTimeline>, FichaError>> _futuro;

  @override
  void initState() {
    super.initState();
    _futuro = inject<ListarTimelineUsecase>()(
      ListarTimelineParameters(atendimentoId: widget.atendimentoId),
    );
  }

  @override
  Widget build(BuildContext context) {
    final muted = context.colors.fgMuted;
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.all(AppSpacing.md),
          child: Row(
            children: [
              const Icon(Icons.history, size: 20),
              const SizedBox(width: AppSpacing.sm),
              Text(
                'História do atendimento',
                style: Theme.of(context).textTheme.titleMedium,
              ),
              const Spacer(),
              IconButton(
                icon: const Icon(Icons.close),
                tooltip: 'Fechar',
                onPressed: () => Navigator.of(context).pop(),
              ),
            ],
          ),
        ),
        Expanded(
          child:
              FutureBuilder<
                ReturnSuccessOrError<List<EventoDaTimeline>, FichaError>
              >(
                future: _futuro,
                builder: (context, snapshot) {
                  if (!snapshot.hasData) {
                    return const Center(child: CircularProgressIndicator());
                  }
                  return switch (snapshot.data!) {
                    Failure(:final error) => AppErrorView(
                      message: error.message,
                    ),
                    Success(:final value) when value.isEmpty =>
                      const AppEmptyView(
                        icon: Icons.history,
                        title: 'Sem história ainda',
                        subtitle: 'Movimentos e anotações aparecem aqui.',
                      ),
                    Success(:final value) => ListView.separated(
                      padding: const EdgeInsets.all(AppSpacing.md),
                      itemCount: value.length,
                      separatorBuilder: (_, _) =>
                          const SizedBox(height: AppSpacing.sm),
                      itemBuilder: (context, i) {
                        final e = value[i];
                        return Row(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Icon(_icone(e.tipo), size: 16, color: muted),
                            const SizedBox(width: AppSpacing.sm),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(e.descricao),
                                  Text(
                                    [
                                      _quando(e.quando),
                                      if (e.autor.isNotEmpty) e.autor,
                                      if (e.automatico) 'automático',
                                    ].join(' · '),
                                    style: Theme.of(context)
                                        .textTheme
                                        .labelSmall
                                        ?.copyWith(color: muted),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        );
                      },
                    ),
                  };
                },
              ),
        ),
      ],
    );
  }

  static IconData _icone(String tipo) => switch (tipo) {
    'aberto' => Icons.play_circle_outline,
    'movido' => Icons.swap_horiz,
    'nota' => Icons.sticky_note_2_outlined,
    'etiqueta' => Icons.label_outline,
    'avaliado' => Icons.star_outline,
    'encerrado' => Icons.flag_outlined,
    _ => Icons.circle_outlined,
  };
}

/// V3 — um CPF ou CNPJ que o cliente escreveu bate com um cadastro. Quem
/// vincula é o atendente; a conversa só sugere.
final class _SugestaoDeCliente extends StatefulWidget {
  final FichaController controller;
  final ContatoDaConversa contato;
  final List<String> documentos;
  final VoidCallback? aoMudar;

  const _SugestaoDeCliente({
    required this.controller,
    required this.contato,
    required this.documentos,
    required this.aoMudar,
  });

  @override
  State<_SugestaoDeCliente> createState() => _SugestaoDeClienteState();
}

final class _SugestaoDeClienteState extends State<_SugestaoDeCliente> {
  ClienteDaConversa? _sugerido;

  /// Documento válido da conversa sem cliente cadastrado: oferece criar.
  String? _documentoNovo;

  /// Cliente criado por "Criar" cujo vínculo ainda não deu certo, junto do
  /// documento com que foi criado: só vale para esse mesmo documento.
  ({String documento, int id})? _criadoPendente;

  /// Uma ação (criar ou vincular) em andamento.
  bool _ocupado = false;

  @override
  void initState() {
    super.initState();
    _buscar();
  }

  @override
  void didUpdateWidget(covariant _SugestaoDeCliente antigo) {
    super.didUpdateWidget(antigo);
    if (!DocumentosDaConversa.mesmosDocumentos(
      antigo.documentos,
      widget.documentos,
    )) {
      // O pendente fica guardado com o seu documento: _criarEVincular só o
      // reaproveita se o documento da ação for o mesmo.
      _buscar();
    }
  }

  /// Conta as buscas: só a mais recente pode mexer na sugestão. Uma busca de
  /// documentos antigos que termina depois da atual é descartada.
  int _geracaoBusca = 0;

  Future<void> _buscar() async {
    final geracao = ++_geracaoBusca;
    for (final documento in widget.documentos.take(3)) {
      final (lista, erro) = await widget.controller.buscarClientes(documento);
      if (!mounted || geracao != _geracaoBusca) return;
      if (erro != null || lista == null) continue;
      for (final cliente in lista) {
        final bate =
            cliente.id > 0 &&
            (cliente.cnpj == documento || cliente.cpf == documento);
        if (bate) {
          setState(() {
            _sugerido = cliente;
            _documentoNovo = null;
          });
          return;
        }
      }
    }
    if (mounted) {
      setState(() {
        _sugerido = null;
        _documentoNovo = widget.documentos.isEmpty
            ? null
            : widget.documentos.first;
      });
    }
  }

  /// Executa [acao] uma por vez: enquanto roda, os botões ficam desabilitados
  /// e um segundo disparo é ignorado (evita duplo clique).
  Future<void> _exclusivo(Future<void> Function() acao) async {
    if (_ocupado) return;
    setState(() => _ocupado = true);
    try {
      await acao();
    } finally {
      if (mounted) setState(() => _ocupado = false);
    }
  }

  Future<void> _vincular(ClienteDaConversa cliente) async {
    // A sugestão pode ser de documentos que a conversa já não mostra (a nova
    // busca ainda não voltou): não liga o contato a um cliente desatualizado.
    final atual = widget.documentos.any(
      (d) => cliente.cpf == d || cliente.cnpj == d,
    );
    if (!atual) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(
          content: Text(
            'Os documentos da conversa mudaram. Confira antes de vincular.',
          ),
        ),
      );
      return;
    }
    final erro = await widget.controller.vincularCliente(
      clienteId: cliente.id,
      contatoId: widget.contato.contatoId,
      vincular: true,
    );
    if (!mounted) return;
    if (erro != null) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(erro.message)));
      return;
    }
    widget.aoMudar?.call();
  }

  /// Nome do cliente criado pela sugestão: o do cadastro do contato; sem ele,
  /// o do perfil do WhatsApp; só no fim o telefone ou o número do contato —
  /// cliente chamado "5588999912191" não ajuda ninguém a achá-lo depois.
  static String _nomeDoClienteNovo(ContatoDaConversa c) => c.nome.isNotEmpty
      ? c.nome
      : c.nomePerfilWhatsapp.isNotEmpty
      ? c.nomePerfilWhatsapp
      : c.nomeParaExibir;

  /// Cria o cliente só com o documento válido e o nome do contato, e vincula.
  /// Os demais campos ficam para o atendente preencher em "Editar cliente".
  /// Se o cliente já foi criado numa tentativa anterior cujo vínculo falhou,
  /// só tenta vincular de novo — criar outra vez duplicaria o documento.
  /// O pendente só é reaproveitado se foi criado com este mesmo [documento].
  Future<void> _criarEVincular(String documento) async {
    final pendente = _criadoPendente;
    int? idNovo = pendente != null && pendente.documento == documento
        ? pendente.id
        : null;
    if (idNovo == null) {
      final pf = documento.length == 11;
      final (idCriado, erroCriar) = await widget.controller.salvarCliente(
        ClienteDaConversa(
          id: 0,
          tipo: pf ? 'pf' : 'pj',
          cpf: pf ? documento : '',
          cnpj: pf ? '' : documento,
          nomeFantasia: _nomeDoClienteNovo(widget.contato),
          telefone: widget.contato.telefone,
        ),
      );
      if (!mounted) return;
      if (erroCriar != null || idCriado == null) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(erroCriar?.message ?? 'Não foi possível criar.'),
          ),
        );
        return;
      }
      // Os documentos da conversa mudaram durante a criação: o cliente foi
      // criado com um documento que a conversa não mostra mais. Não vincula
      // nem guarda o id — vincular agora poderia ligar o contato ao cliente
      // errado. O atendente confere.
      if (!widget.documentos.contains(documento)) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(
              'Cliente criado com o documento $documento, mas os documentos '
              'da conversa mudaram. Confira antes de vincular.',
            ),
          ),
        );
        return;
      }
      // Guarda já: se o vínculo falhar, o próximo clique reaproveita este id.
      _criadoPendente = (documento: documento, id: idCriado);
      idNovo = idCriado;
    }
    final erroVincular = await widget.controller.vincularCliente(
      clienteId: idNovo,
      contatoId: widget.contato.contatoId,
      vincular: true,
    );
    if (!mounted) return;
    if (erroVincular != null) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(erroVincular.message)));
      return;
    }
    _criadoPendente = null;
    widget.aoMudar?.call();
  }

  @override
  Widget build(BuildContext context) {
    final cliente = _sugerido;
    final documentoNovo = _documentoNovo;
    if (cliente == null && documentoNovo == null) {
      return const SizedBox.shrink();
    }
    final String texto;
    final String acao;
    final VoidCallback? onPressed;
    if (cliente != null) {
      final nome = cliente.nomeFantasia.isNotEmpty
          ? cliente.nomeFantasia
          : 'cliente #${cliente.id}';
      texto = 'Pela conversa, parece ser $nome.';
      acao = 'Vincular';
      onPressed = _ocupado ? null : () => _exclusivo(() => _vincular(cliente));
    } else {
      texto = 'Criar cliente com estes dados?';
      acao = 'Criar';
      onPressed = _ocupado
          ? null
          : () => _exclusivo(() => _criarEVincular(documentoNovo!));
    }
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: DecoratedBox(
        decoration: BoxDecoration(
          border: Border.all(color: context.colors.fgMuted),
          borderRadius: BorderRadius.circular(8),
        ),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(10, 6, 6, 6),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  texto,
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ),
              TextButton(onPressed: onPressed, child: Text(acao)),
            ],
          ),
        ),
      ),
    );
  }
}

/// C4 (plano 44) — "Completar pelo CNPJ", quando o cliente vinculado tem CNPJ
/// ou a conversa trouxe um. Some para pessoa física e sem CNPJ válido.
final class _BotaoCompletarPeloCnpj extends StatefulWidget {
  final FichaController controller;
  final CompletarPeloCnpj completar;
  final int clienteId;
  final List<String> documentos;
  final VoidCallback? aoMudar;

  const _BotaoCompletarPeloCnpj({
    super.key,
    required this.controller,
    required this.completar,
    required this.clienteId,
    required this.documentos,
    required this.aoMudar,
  });

  @override
  State<_BotaoCompletarPeloCnpj> createState() =>
      _BotaoCompletarPeloCnpjState();
}

final class _BotaoCompletarPeloCnpjState
    extends State<_BotaoCompletarPeloCnpj> {
  ClienteDaConversa? _cliente;
  bool _ocupado = false;

  @override
  void initState() {
    super.initState();
    unawaited(_carregar());
  }

  Future<ClienteDaConversa?> _carregar() async {
    final (cliente, _) = await widget.controller.obterCliente(widget.clienteId);
    if (mounted && cliente != null) setState(() => _cliente = cliente);
    return cliente;
  }

  /// O CNPJ do cadastro; sem ele, o primeiro que o cliente escreveu.
  String? _cnpjDe(ClienteDaConversa cliente) {
    if (cliente.tipo == 'pf') return null;
    if (cliente.cnpj.isNotEmpty) {
      return DocumentosDaConversa.cnpjValido(cliente.cnpj)
          ? cliente.cnpj
          : null;
    }
    return widget.documentos.where(DocumentosDaConversa.cnpjValido).firstOrNull;
  }

  Future<void> _abrir() async {
    setState(() => _ocupado = true);
    try {
      // Relê: o cadastro pode ter mudado desde que a ficha abriu, e o
      // formulário grava todos os campos.
      final (cliente, erro) = await widget.controller.obterCliente(
        widget.clienteId,
      );
      if (!mounted) return;
      final cnpj = cliente == null ? null : _cnpjDe(cliente);
      if (cliente == null || cnpj == null) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(
              erro?.message ?? 'Este cliente não tem mais um CNPJ válido.',
            ),
          ),
        );
        return;
      }
      final salvou = await widget.completar.abrir(
        context,
        cliente.comCnpj(cnpj),
      );
      if (!salvou) return;
      if (mounted) await _carregar();
      widget.aoMudar?.call();
    } finally {
      if (mounted) setState(() => _ocupado = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final cliente = _cliente;
    if (cliente == null || _cnpjDe(cliente) == null) {
      return const SizedBox.shrink();
    }
    return Align(
      alignment: Alignment.centerLeft,
      child: TextButton.icon(
        icon: const Icon(Icons.manage_search, size: 16),
        label: const Text('Completar pelo CNPJ'),
        onPressed: _ocupado ? null : _abrir,
      ),
    );
  }
}

/// Contato e cliente da conversa, editáveis sem sair do atendimento.
final class _SecaoContatoECliente extends StatelessWidget {
  final FichaController controller;
  final ContatoDaConversa? contato;
  final VoidCallback? aoMudar;
  final List<String> documentos;

  const _SecaoContatoECliente({
    required this.controller,
    required this.contato,
    required this.aoMudar,
    this.documentos = const [],
  });

  @override
  Widget build(BuildContext context) {
    final c = contato;
    if (c == null) return const SizedBox.shrink();
    final muted = context.colors.fgMuted;
    final estilo = Theme.of(
      context,
    ).textTheme.bodySmall?.copyWith(color: muted, fontSize: 12);
    final tituloCliente = Theme.of(
      context,
    ).textTheme.bodySmall?.copyWith(fontWeight: FontWeight.w600);
    return _Secao(
      titulo: 'Contato e cliente',
      acao: IconButton(
        icon: const Icon(Icons.edit_outlined, size: 16),
        tooltip: 'Editar contato',
        visualDensity: VisualDensity.compact,
        onPressed: () => _editarContato(context, c),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            c.nomeParaExibir,
            style: Theme.of(
              context,
            ).textTheme.bodyMedium?.copyWith(fontWeight: FontWeight.w600),
          ),
          if (c.telefone.isNotEmpty) Text(c.telefone, style: estilo),
          // V1 — o nome que a pessoa pôs no próprio WhatsApp, só leitura. Some
          // quando é igual ao nome do cadastro, para não repetir a linha.
          if (c.nomePerfilWhatsapp.isNotEmpty &&
              c.nomePerfilWhatsapp != c.nomeParaExibir)
            Text('No WhatsApp: ${c.nomePerfilWhatsapp}', style: estilo),
          if (c.email.isNotEmpty)
            Text(
              c.camposPelaIa.contains('email')
                  ? '${c.email} · pela conversa'
                  : c.email,
              style: estilo,
            ),
          if (c.cargo.isNotEmpty) Text('Cargo: ${c.cargo}', style: estilo),
          if (c.segmento.isNotEmpty)
            Text('Segmento: ${c.segmento}', style: estilo),
          if (c.observacoes.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 6),
              child: Text(c.observacoes, style: estilo),
            ),
          const SizedBox(height: 10),
          if (c.clienteId > 0)
            Row(
              children: [
                Icon(Icons.business_outlined, size: 16, color: muted),
                const SizedBox(width: 6),
                Expanded(
                  child: Text(
                    c.clienteNome.isEmpty
                        ? 'Cliente #${c.clienteId}'
                        : c.clienteNome,
                    style: tituloCliente,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
                IconButton(
                  icon: const Icon(Icons.edit_outlined, size: 16),
                  tooltip: 'Editar cliente',
                  visualDensity: VisualDensity.compact,
                  onPressed: () => _editarCliente(context, c),
                ),
                TextButton(
                  onPressed: () => _desvincular(context, c),
                  child: const Text('Desvincular'),
                ),
              ],
            )
          else
            Align(
              alignment: Alignment.centerLeft,
              child: OutlinedButton.icon(
                icon: const Icon(Icons.link, size: 16),
                label: const Text('Vincular a cliente'),
                onPressed: () => _vincular(context, c),
              ),
            ),
          if (CompletarPeloCnpj.registrado case final completar?
              when c.clienteId > 0 && quadroPodeEscrever())
            _BotaoCompletarPeloCnpj(
              key: ValueKey('completar-cnpj-${c.clienteId}'),
              controller: controller,
              completar: completar,
              clienteId: c.clienteId,
              documentos: documentos,
              aoMudar: aoMudar,
            ),
          if (c.clienteId == 0 && documentos.isNotEmpty)
            _SugestaoDeCliente(
              controller: controller,
              contato: c,
              documentos: documentos,
              aoMudar: aoMudar,
            ),
          Align(
            alignment: Alignment.centerLeft,
            child: TextButton.icon(
              icon: const Icon(Icons.block, size: 16),
              label: const Text('Não atender este número'),
              onPressed: c.telefone.isEmpty
                  ? null
                  : () => _naoAtender(context, c),
            ),
          ),
        ],
      ),
    );
  }

  Future<void> _naoAtender(BuildContext context, ContatoDaConversa c) async {
    final confirmado = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        title: Text('Não atender ${c.telefone}?'),
        content: const Text(
          'O bot deixa de responder este número e mensagens novas não abrem atendimento.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(false),
            child: const Text('Cancelar'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(dialogContext).pop(true),
            child: const Text('Não atender'),
          ),
        ],
      ),
    );
    if (confirmado != true || !context.mounted) return;
    final erro = await controller.ignorarNumero(
      nome: c.nomeParaExibir,
      telefone: c.telefone,
    );
    if (!context.mounted) return;
    _avisar(context, erro?.message ?? 'Número marcado como não atendido.');
  }

  void _avisar(BuildContext context, String mensagem) => ScaffoldMessenger.of(
    context,
  ).showSnackBar(SnackBar(content: Text(mensagem)));

  Widget _campo(
    TextEditingController c,
    String rotulo, {
    int linhas = 1,
    String? ajuda,
  }) => Padding(
    padding: const EdgeInsets.only(bottom: 8),
    child: TextField(
      controller: c,
      minLines: 1,
      maxLines: linhas,
      decoration: InputDecoration(
        labelText: rotulo,
        helperText: ajuda,
        isDense: true,
      ),
    ),
  );

  Future<void> _editarContato(BuildContext context, ContatoDaConversa c) async {
    final nome = TextEditingController(text: c.nome);
    final email = TextEditingController(text: c.email);
    final cargo = TextEditingController(text: c.cargo);
    final segmento = TextEditingController(text: c.segmento);
    final observacoes = TextEditingController(text: c.observacoes);
    await showDialog<void>(
      context: context,
      builder: (dialogContext) => DialogoComCampos(
        campos: [nome, email, cargo, segmento, observacoes],
        builder: (_) => AlertDialog(
          title: const Text('Editar contato'),
          content: SizedBox(
            width: 360,
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  _campo(nome, 'Nome'),
                  _campo(email, 'E-mail'),
                  _campo(cargo, 'Cargo'),
                  _campo(segmento, 'Segmento'),
                  _campo(observacoes, 'Observações', linhas: 3),
                ],
              ),
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(dialogContext).pop(),
              child: const Text('Cancelar'),
            ),
            FilledButton(
              onPressed: () async {
                final erro = await controller.editarContato(
                  contatoId: c.contatoId,
                  nome: nome.text.trim(),
                  email: email.text.trim(),
                  cargo: cargo.text.trim(),
                  segmento: segmento.text.trim(),
                  observacoes: observacoes.text.trim(),
                );
                if (!dialogContext.mounted) return;
                if (erro != null) {
                  _avisar(context, erro.message);
                  return;
                }
                Navigator.of(dialogContext).pop();
                aoMudar?.call();
              },
              child: const Text('Salvar'),
            ),
          ],
        ),
      ),
    );
  }

  Future<void> _editarCliente(BuildContext context, ContatoDaConversa c) async {
    final (atual, erro) = await controller.obterCliente(c.clienteId);
    if (!context.mounted) return;
    if (erro != null || atual == null) {
      _avisar(context, erro?.message ?? 'Cliente não encontrado.');
      return;
    }
    await _formularioCliente(context, dados: atual, contatoId: c.contatoId);
  }

  Future<void> _formularioCliente(
    BuildContext context, {
    required ClienteDaConversa dados,
    required int contatoId,
  }) async {
    final campos = <String, TextEditingController>{
      'nome': TextEditingController(text: dados.nomeFantasia),
      'razao': TextEditingController(text: dados.razaoSocial),
      'cnpj': TextEditingController(text: dados.cnpj),
      'cpf': TextEditingController(text: dados.cpf),
      'telefone': TextEditingController(text: dados.telefone),
      'site': TextEditingController(text: dados.site),
      'segmento': TextEditingController(text: dados.segmento),
      'cargo': TextEditingController(text: dados.cargoResponsavel),
      'observacoes': TextEditingController(text: dados.observacoes),
      'cep': TextEditingController(text: dados.cep),
      'logradouro': TextEditingController(text: dados.logradouro),
      'numero': TextEditingController(text: dados.numero),
      'complemento': TextEditingController(text: dados.complemento),
      'bairro': TextEditingController(text: dados.bairro),
      'cidade': TextEditingController(text: dados.cidade),
      'uf': TextEditingController(text: dados.uf),
    };
    var tipo = dados.tipo;
    await showDialog<void>(
      context: context,
      builder: (dialogContext) => DialogoComCampos(
        campos: campos.values.toList(),
        builder: (_) => StatefulBuilder(
          builder: (ctx, setDialog) => AlertDialog(
            title: Text(dados.id > 0 ? 'Editar cliente' : 'Novo cliente'),
            content: SizedBox(
              width: 420,
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    DropdownButtonFormField<String>(
                      initialValue: tipo,
                      decoration: const InputDecoration(
                        labelText: 'Tipo',
                        isDense: true,
                      ),
                      items: const [
                        DropdownMenuItem(
                          value: '',
                          child: Text('Não informado'),
                        ),
                        DropdownMenuItem(
                          value: 'pj',
                          child: Text('Pessoa jurídica'),
                        ),
                        DropdownMenuItem(
                          value: 'pf',
                          child: Text('Pessoa física'),
                        ),
                      ],
                      onChanged: (v) => setDialog(() => tipo = v ?? ''),
                    ),
                    const SizedBox(height: 8),
                    _campo(campos['nome']!, 'Nome fantasia *'),
                    _campo(campos['razao']!, 'Razão social'),
                    _campo(campos['cnpj']!, 'CNPJ'),
                    _campo(campos['cpf']!, 'CPF'),
                    _campo(campos['telefone']!, 'Telefone'),
                    _campo(campos['site']!, 'Site'),
                    _campo(campos['segmento']!, 'Segmento'),
                    _campo(campos['cargo']!, 'Cargo do responsável'),
                    _campo(campos['observacoes']!, 'Observações', linhas: 3),
                    _campo(
                      campos['cep']!,
                      'CEP',
                      ajuda: dados.camposPelaIa.contains('cep')
                          ? 'Preenchido pela conversa'
                          : null,
                    ),
                    _campo(
                      campos['logradouro']!,
                      'Logradouro',
                      ajuda: dados.camposPelaIa.contains('logradouro')
                          ? 'Preenchido pela conversa'
                          : null,
                    ),
                    _campo(
                      campos['numero']!,
                      'Número',
                      ajuda: dados.camposPelaIa.contains('numero')
                          ? 'Preenchido pela conversa'
                          : null,
                    ),
                    _campo(
                      campos['complemento']!,
                      'Complemento',
                      ajuda: dados.camposPelaIa.contains('complemento')
                          ? 'Preenchido pela conversa'
                          : null,
                    ),
                    _campo(
                      campos['bairro']!,
                      'Bairro',
                      ajuda: dados.camposPelaIa.contains('bairro')
                          ? 'Preenchido pela conversa'
                          : null,
                    ),
                    _campo(
                      campos['cidade']!,
                      'Cidade',
                      ajuda: dados.camposPelaIa.contains('cidade')
                          ? 'Preenchido pela conversa'
                          : null,
                    ),
                    _campo(
                      campos['uf']!,
                      'UF',
                      ajuda: dados.camposPelaIa.contains('uf')
                          ? 'Preenchido pela conversa'
                          : null,
                    ),
                  ],
                ),
              ),
            ),
            actions: [
              TextButton(
                onPressed: () => Navigator.of(dialogContext).pop(),
                child: const Text('Cancelar'),
              ),
              FilledButton(
                onPressed: () async {
                  final nome = campos['nome']!.text.trim();
                  if (nome.isEmpty) {
                    _avisar(context, 'Informe o nome fantasia.');
                    return;
                  }
                  String t(String chave) => campos[chave]!.text.trim();
                  final (id, erroSalvar) = await controller.salvarCliente(
                    ClienteDaConversa(
                      id: dados.id,
                      nomeFantasia: nome,
                      razaoSocial: t('razao'),
                      tipo: tipo,
                      cnpj: t('cnpj'),
                      cpf: t('cpf'),
                      telefone: t('telefone'),
                      site: t('site'),
                      segmento: t('segmento'),
                      cargoResponsavel: t('cargo'),
                      email: dados.email,
                      observacoes: t('observacoes'),
                      cep: t('cep'),
                      logradouro: t('logradouro'),
                      numero: t('numero'),
                      complemento: t('complemento'),
                      bairro: t('bairro'),
                      cidade: t('cidade'),
                      uf: t('uf').toUpperCase(),
                    ),
                  );
                  if (!dialogContext.mounted) return;
                  if (erroSalvar != null || id == null) {
                    _avisar(
                      context,
                      erroSalvar?.message ?? 'Não foi possível salvar.',
                    );
                    return;
                  }
                  if (dados.id == 0 && contatoId > 0) {
                    final erroVinculo = await controller.vincularCliente(
                      clienteId: id,
                      contatoId: contatoId,
                      vincular: true,
                    );
                    if (!dialogContext.mounted) return;
                    if (erroVinculo != null) {
                      _avisar(context, erroVinculo.message);
                      return;
                    }
                  }
                  Navigator.of(dialogContext).pop();
                  aoMudar?.call();
                },
                child: const Text('Salvar'),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Future<void> _vincular(BuildContext context, ContatoDaConversa c) async {
    final busca = TextEditingController();
    var resultados = <ClienteDaConversa>[];
    var buscando = false;
    // Conta as buscas: cada tecla dispara uma, e a resposta de um termo
    // antigo pode chegar depois da do termo atual. Só a mais recente mexe na
    // lista — senão o atendente via (e vinculava) o resultado de outra busca.
    var geracaoBusca = 0;
    await showDialog<void>(
      context: context,
      builder: (dialogContext) => DialogoComCampos(
        campos: [busca],
        builder: (_) => StatefulBuilder(
          builder: (ctx, setDialog) => AlertDialog(
            title: const Text('Vincular a cliente'),
            content: SizedBox(
              width: 380,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  TextField(
                    controller: busca,
                    autofocus: true,
                    decoration: const InputDecoration(
                      labelText: 'Nome, CPF/CNPJ ou telefone',
                      prefixIcon: Icon(Icons.search),
                      isDense: true,
                    ),
                    onChanged: (termo) async {
                      final geracao = ++geracaoBusca;
                      setDialog(() => buscando = true);
                      final (lista, erro) = await controller.buscarClientes(
                        termo.trim(),
                      );
                      if (!ctx.mounted || geracao != geracaoBusca) return;
                      setDialog(() {
                        buscando = false;
                        resultados = lista ?? <ClienteDaConversa>[];
                      });
                      if (erro != null) _avisar(context, erro.message);
                    },
                  ),
                  if (buscando) const LinearProgressIndicator(),
                  const SizedBox(height: 6),
                  ConstrainedBox(
                    constraints: const BoxConstraints(maxHeight: 260),
                    child: ListView(
                      shrinkWrap: true,
                      children: [
                        for (final r in resultados)
                          ListTile(
                            dense: true,
                            title: Text(r.nomeFantasia),
                            subtitle: Text(r.cnpj.isNotEmpty ? r.cnpj : r.cpf),
                            onTap: () async {
                              final erro = await controller.vincularCliente(
                                clienteId: r.id,
                                contatoId: c.contatoId,
                                vincular: true,
                              );
                              if (!dialogContext.mounted) return;
                              if (erro != null) {
                                _avisar(context, erro.message);
                                return;
                              }
                              Navigator.of(dialogContext).pop();
                              aoMudar?.call();
                            },
                          ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
            actions: [
              TextButton(
                onPressed: () {
                  Navigator.of(dialogContext).pop();
                  _formularioCliente(
                    context,
                    dados: const ClienteDaConversa(id: 0),
                    contatoId: c.contatoId,
                  );
                },
                child: const Text('Criar cliente'),
              ),
              TextButton(
                onPressed: () => Navigator.of(dialogContext).pop(),
                child: const Text('Fechar'),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Future<void> _desvincular(BuildContext context, ContatoDaConversa c) async {
    final confirmado = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        title: const Text('Desvincular cliente?'),
        content: const Text(
          'O contato deixa de estar ligado a este cliente. Os dados dos dois continuam.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(false),
            child: const Text('Cancelar'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(dialogContext).pop(true),
            child: const Text('Desvincular'),
          ),
        ],
      ),
    );
    if (confirmado != true || !context.mounted) return;
    final erro = await controller.vincularCliente(
      clienteId: c.clienteId,
      contatoId: c.contatoId,
      vincular: false,
    );
    if (!context.mounted) return;
    if (erro != null) {
      _avisar(context, erro.message);
      return;
    }
    aoMudar?.call();
  }
}
